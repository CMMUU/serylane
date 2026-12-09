import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { readFileSync, mkdtempSync, mkdirSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import ts from "typescript";
import { verifyUpdateSignature } from "../scripts/verify-update-signature.mjs";
import { root, verifyVersions, setVersion, verifyReleaseReady } from "../scripts/version.mjs";
import { verifyProductDocs } from "../scripts/product-docs.mjs";

test("current product documentation matches actual version, capabilities and node constraints", () => {
  verifyProductDocs();
});

const source = readFileSync(new URL("../src/app-update.ts", import.meta.url), "utf8");
const compiled = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2020, module: ts.ModuleKind.ESNext } }).outputText;
const { backgroundUpdateVersion, describeAppUpdate, updateSourceLabel, shouldAcceptUpdatePoll } = await import(`data:text/javascript;base64,${Buffer.from(compiled).toString("base64")}`);
const status = (phase, available = true) => ({ phase, info: { available, source: "hk", latestVersion: "v1.0.0" }, downloadedBytes: 50, totalBytes: 100, error: "HTTP 403" });

test("installation only becomes available after native verification of a newer release", () => {
  for (const phase of ["idle", "checking", "current", "ahead", "available", "downloading", "installing", "cancelled", "failed"]) assert.equal(describeAppUpdate(status(phase)).canInstall, false, phase);
  assert.equal(describeAppUpdate(status("ready")).canInstall, true);
  assert.equal(describeAppUpdate(status("ready", false)).canInstall, false);
  assert.equal(describeAppUpdate({ ...status("ready"), info: null }).canInstall, false);
});
test("failure and cancel can retry, but active operations cannot start another download", () => {
  for (const phase of ["available", "failed", "cancelled"]) assert.equal(describeAppUpdate(status(phase)).canDownload, true);
  for (const phase of ["checking", "downloading", "installing", "ready"]) assert.equal(describeAppUpdate(status(phase)).canDownload, false);
  assert.match(describeAppUpdate(status("available")).detail, /下载中心/);
  assert.match(describeAppUpdate(status("ahead", false)).detail, /保留当前版本/);
  assert.match(describeAppUpdate(status("failed")).detail, /HTTP 403.*重试/);
});
test("download progress is bounded and never NaN", () => {
  assert.equal(describeAppUpdate(status("downloading")).progress, 50);
  assert.equal(describeAppUpdate({ ...status("downloading"), downloadedBytes: 500 }).progress, 100);
  assert.equal(describeAppUpdate({ ...status("downloading"), totalBytes: 0 }).progress, 0);
});
test("update settings display the actual source in the result", () => {
  const settings = readFileSync(new URL("../src/settings-view.ts", import.meta.url), "utf8");
  const preferences = settings.match(/<form id="update-preferences-form">([\s\S]*?)<\/form>/)?.[1];
  assert.ok(preferences);
  assert.doesNotMatch(preferences, /更新来源|update-path-order/);
  assert.match(settings, /更新来源<\/span><strong id="app-update-source">/);
  assert.equal(updateSourceLabel("github"), "GitHub 直连");
  assert.equal(updateSourceLabel("github_accelerator"), "GitHub 加速代理");
  assert.equal(updateSourceLabel("github_proxy"), "GitHub（Serylane 代理）");
  assert.equal(updateSourceLabel("hk"), "下载中心");
  assert.match(describeAppUpdate({ ...status("failed"), error: null }).detail, /更新来源暂不可用.*重试/);
});

test("background notification deduplicates newer versions and ignores current or failed checks", () => {
  const pending = { ...status("available"), noticeVersion: "v1.0.0" };
  assert.equal(backgroundUpdateVersion(pending, new Set()), "v1.0.0");
  assert.equal(backgroundUpdateVersion(pending, new Set(["v1.0.0"])), null);
  assert.equal(backgroundUpdateVersion({ ...pending, phase: "ready" }, new Set()), "v1.0.0");
  assert.equal(backgroundUpdateVersion({ ...pending, noticeVersion: "v1.0.1" }, new Set()), null);
  assert.equal(backgroundUpdateVersion(status("available"), new Set()), null);
  assert.equal(backgroundUpdateVersion(status("current", false), new Set()), null);
  assert.equal(backgroundUpdateVersion(status("failed"), new Set()), null);
  assert.equal(backgroundUpdateVersion({ ...status("failed"), info: null }, new Set()), null);
  const main = readFileSync(new URL("../src/main.ts", import.meta.url), "utf8");
  assert.match(main, /function openUpdateSettings\(\)[\s\S]*?navigate\("settings"\)[\s\S]*?app-update-download[\s\S]*?scrollIntoView/);
  assert.match(main, /#sidebar-version-link"\)!\.addEventListener\("click", openUpdateSettings\)/);
  assert.match(main, /#app-update-notice-open"\)!\.addEventListener\("click", openUpdateSettings\)/);
});

test("updater uses confirmed native installation and separately saved non-network preferences", () => {
  const api = readFileSync(new URL("../src/api.ts", import.meta.url), "utf8");
  const main = readFileSync(new URL("../src/main.ts", import.meta.url), "utf8");
  const rust = readFileSync(new URL("../src-tauri/src/app_update.rs", import.meta.url), "utf8") + readFileSync(new URL("../src-tauri/src/app_update/transaction.rs", import.meta.url), "utf8");
  assert.match(api, /invoke<void>\("install_app_update", \{ versionTag, confirmed \}\)/);
  assert.match(main, /if \(!confirmed\) \{ appUpdateActionBusy = false; renderAppUpdate\(\); return; \}[\s\S]*api\.installAppUpdate\(version, true\)/);
  assert.match(rust, /UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs\(6 \* 60 \* 60\)/);
  assert.match(rust, /background_check\(&app, Check::Startup\)/);
  assert.match(main, /listen\("app-update-changed",[\s\S]*?\.then\(refreshAppUpdateStatus\)/);
  assert.match(main, /saveUpdatePreferences/);
  assert.match(rust, /candidate\s*\.update\s*\.install\(bytes\)/);
  assert.match(rust, /prepare_app_upgrade\(&self\.app, target\)/);
  assert.match(rust, /rollback_app_upgrade\(&self\.app\)/);
  assert.ok(rust.indexOf("if !confirmed") < rust.indexOf("let candidate = {", rust.indexOf("pub async fn install_app_update")));
  assert.doesNotMatch(api, /downloadAndInstall|install_app_update[^\n]*(?:url|path|bytes)/);
});

function signedFixture(algorithm = "ED") {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const rawKey = publicKey.export({ type: "spki", format: "der" }).subarray(-32);
  const keyId = Buffer.from("fixture1");
  const bytes = Buffer.from("synthetic updater bytes; never an executable");
  const signature = sign(null, algorithm === "ED" ? createHash("blake2b512").update(bytes).digest() : bytes, privateKey);
  const comment = "timestamp:1000\tfile:fixture.bin";
  const global = sign(null, Buffer.concat([signature, Buffer.from(comment)]), privateKey);
  const encode = (value) => Buffer.from(value).toString("base64");
  const publicText = encode(`untrusted comment: test public key\n${encode(Buffer.concat([Buffer.from("Ed"), keyId, rawKey]))}\n`);
  const signatureText = encode(`untrusted comment: test signature\n${encode(Buffer.concat([Buffer.from(algorithm), keyId, signature]))}\ntrusted comment: ${comment}\n${encode(global)}\n`);
  return { bytes, publicText, signatureText };
}
test("publication verifies both Minisign file and comment signatures with native crypto", () => {
  for (const algorithm of ["Ed", "ED"]) {
    const fixture = signedFixture(algorithm);
    assert.equal(verifyUpdateSignature(fixture.bytes, fixture.signatureText, fixture.publicText), true);
    assert.throws(() => verifyUpdateSignature(Buffer.from("tampered"), fixture.signatureText, fixture.publicText), /verification failed/);
    const changedComment = Buffer.from(Buffer.from(fixture.signatureText, "base64").toString().replace("timestamp:1000", "timestamp:2000")).toString("base64");
    assert.throws(() => verifyUpdateSignature(fixture.bytes, changedComment, fixture.publicText), /verification failed/);
    assert.throws(() => verifyUpdateSignature(fixture.bytes, fixture.signatureText, signedFixture().publicText), /verification failed/);
    assert.throws(() => verifyUpdateSignature(fixture.bytes, "invalid!", fixture.publicText));
  }
});
test("all version fields and tag are gated; a single command updates every version", () => {
  const version = verifyVersions();
  assert.equal(verifyVersions(root, `v${version}`), version);
  assert.throws(() => verifyVersions(root, "v999.0.0"), /does not match/);
  const fixture = mkdtempSync(join(tmpdir(), "routedeck-version-test-"));
  try {
    mkdirSync(join(fixture, "src-tauri"));
    for (const path of ["package.json", "package-lock.json", "src-tauri/Cargo.toml", "src-tauri/Cargo.lock", "src-tauri/tauri.conf.json"]) writeFileSync(join(fixture, path), readFileSync(join(root, path)));
    assert.equal(setVersion("1.23.4", fixture), "1.23.4");
    assert.throws(() => verifyReleaseReady(fixture), /Reviewed release notes are required/);
    mkdirSync(join(fixture, "docs"));
    writeFileSync(join(fixture, "docs/发布说明-v1.23.4.md"), " \n");
    assert.throws(() => verifyReleaseReady(fixture), /Reviewed release notes are required/);
    writeFileSync(join(fixture, "docs/发布说明-v1.23.4.md"), "# Serylane v1.23.4\n\nSynthetic release notes.\n");
    assert.equal(verifyReleaseReady(fixture), "1.23.4");
    const lock = JSON.parse(readFileSync(join(fixture, "package-lock.json")));
    lock.version = "0.0.1";
    writeFileSync(join(fixture, "package-lock.json"), JSON.stringify(lock));
    assert.throws(() => verifyVersions(fixture), /Version mismatch/);
    assert.throws(() => setVersion("v1.2.3", fixture), /Expected stable/);
  } finally {
    assert.ok(fixture.startsWith(join(tmpdir(), "routedeck-version-test-")));
    rmSync(fixture, { recursive: true });
  }
});

test("release notes are present and checked before the bundle/tag pipeline", () => {
  assert.equal(verifyReleaseReady(), verifyVersions());
  const workflow = readFileSync(join(root, ".github/workflows/release.yml"), "utf8");
  const sourceJob = workflow.slice(workflow.indexOf("  source:"), workflow.indexOf("  bundle:"));
  assert.match(sourceJob, /node scripts\/version\.mjs --release-ready/);
});

test("download center and absent status have distinct labels", () => {
  assert.equal(updateSourceLabel("hk"), "下载中心");
  assert.equal(updateSourceLabel(undefined), "—");
});

test("desktop update copy uses region-neutral source labels in every phase", () => {
  const settings = readFileSync(new URL("../src/settings-view.ts", import.meta.url), "utf8");
  const backend = readFileSync(new URL("../src-tauri/src/app_update.rs", import.meta.url), "utf8");
  assert.doesNotMatch(settings + source + backend, /香港|Hong[ -]?Kong|HK 下载/i);
  assert.match(backend, /Self::Hk => "下载中心"/);
  for (const phase of ["idle", "checking", "current", "ahead", "available", "downloading", "ready", "installing", "cancelled", "failed"]) {
    const result = describeAppUpdate({ ...status(phase), info: { ...status(phase).info, source: "hk" }, error: "下载中心：连接暂不可用" });
    assert.doesNotMatch([result.badge, result.label, result.detail].join(" "), /香港|Hong[ -]?Kong|HK 下载/i);
  }
});

test("download source, current network path and installation stages are not confused", () => {
  for (const [source, label] of [["hk", "下载中心"]]) {
    const view = describeAppUpdate({ ...status("downloading"), info: { ...status("downloading").info, source }, networkPath: "经 Serylane 当前代理" });
    assert.match(view.label, new RegExp(label));
    assert.match(view.detail, /经 Serylane 当前代理/);
  }
  assert.match(describeAppUpdate({...status("installing"), stage: "preflight"}).detail, /尚未停止代理/);
  assert.match(describeAppUpdate({...status("installing"), stage: "replacing"}).label, /替换应用/);
});


test("only native retained preflight packages expose reinstall without redownload", () => {
  const retry = { ...status("failed"), stage: "preflight", retryInstall: true };
  const view = describeAppUpdate(retry);
  assert.equal(view.canInstall, true);
  assert.equal(view.canDownload, false);
  assert.equal(view.installLabel, "重新安装");
  assert.match(view.label, /代理未停止/);
  assert.match(view.detail, /无需重复下载/);
  for (const stage of ["stopping", "services", "replacing", "restarting", "verify", "download"]) {
    assert.equal(describeAppUpdate({ ...retry, stage }).canInstall, false);
  }
  assert.equal(describeAppUpdate({ ...retry, retryInstall: false }).canInstall, false);
  assert.equal(describeAppUpdate({ ...retry, info: null }).canInstall, false);
  assert.match(describeAppUpdate({ ...retry, stage: "replacing" }).detail, /恢复资料保留/);
});
test("bundle validation, retry ownership and macOS release acceptance stay wired", () => {
  const backup = readFileSync(new URL("../src-tauri/src/macos_update_install.rs", import.meta.url), "utf8");
  const update = readFileSync(new URL("../src-tauri/src/app_update.rs", import.meta.url), "utf8") + readFileSync(new URL("../src-tauri/src/app_update/transaction.rs", import.meta.url), "utf8");
  const workflow = readFileSync(new URL("../.github/workflows/release.yml", import.meta.url), "utf8");
  assert.match(backup, /validate_bundle/);
  assert.doesNotMatch(backup, /codesign::validate\(/);
  assert.match(backup, /directory\.keep\(/);
  assert.match(workflow, /test-macos-updater.sh src-tauri\/target\/release\/bundle\/macos\/Serylane.app/);
  const install = update.slice(update.indexOf("pub async fn install_app_update"));
  assert.match(install, /stage\("stopping"\)\?;[\s\S]*?\.ready[\s\S]*?\.take\(\)/);
  assert.match(install, /update_receipt::failed/);
});

test("confirmation is covered by the update busy guard and backdrop ignores opener double clicks", () => {
  const main = readFileSync(new URL("../src/main.ts", import.meta.url), "utf8");
  const handler = main.slice(main.indexOf('$("#app-update-install")!.addEventListener'));
  assert.ok(handler.indexOf("appUpdateActionBusy = true;") < handler.indexOf("await confirmAction"));
  assert.match(main, /if \(target.id === "confirmation-modal"\) \{\s*if \(event.detail > 1\) return/);
});


test("preflight errors preserve the actual recovery instruction instead of always recommending redownload", () => {
  const identity = describeAppUpdate({ ...status("failed"), stage: "preflight", retryInstall: false, error: "更新包的平台、架构或安装格式与当前应用不匹配，请使用对应系统的完整安装包" });
  assert.match(identity.detail, /完整安装包/);
  assert.doesNotMatch(identity.detail, /请重新下载/);
  const digest = describeAppUpdate({ ...status("failed"), stage: "preflight", retryInstall: false, error: "更新包 SHA-256 校验失败，请重新下载；未执行安装" });
  assert.match(digest.detail, /请重新下载/);
});

test("release gates execute the shared product coordinator and a new-process probe", () => {
  const backend = readFileSync(new URL("../src-tauri/src/app_update.rs", import.meta.url), "utf8");
  const native = readFileSync(new URL("../src-tauri/src/app_update/native_tests.rs", import.meta.url), "utf8");
  const windows = readFileSync(new URL("../scripts/test-windows-installers.ps1", import.meta.url), "utf8");
  const workflow = readFileSync(new URL("../.github/workflows/release.yml", import.meta.url), "utf8");
  assert.match(backend, /transaction::run_install/);
  assert.doesNotMatch(backend, /update\.target == tauri_plugin_updater::target/);
  assert.match(native, /run_install\(/);
  assert.match(native, /--serylane-update-probe/);
  assert.match(windows, /updater_native_windows_installer_child/);
  assert.match(windows, /GetValue\('DisplayVersion', ''\) -eq \$version/);
  assert.match(windows, /GetValue\('MainBinaryName', ''\) -eq 'serylane.exe'/);
  assert.match(windows, /Upgrade left the old main executable behind/);
  assert.match(workflow, /test-native-updater.py/);
});


test("download recovery distinguishes retries, sources and history without enabling install", () => {
  for (const stage of ["retrying", "recovering"]) {
    const view = describeAppUpdate({ ...status("downloading"), stage, message: "正在重新确认下载中心同版本更新包", networkPath: "经 Serylane 当前代理" });
    assert.equal(view.label, "正在重新确认下载中心同版本更新包");
    assert.match(view.detail, /经 Serylane 当前代理/);
    assert.equal(view.canInstall, false); assert.equal(view.canDownload, false); assert.equal(view.busy, true);
  }
  const source = readFileSync(new URL("../src/settings-view.ts", import.meta.url), "utf8");
  assert.match(source, /历史安装记录（与本次下载分开）/);
  assert.match(source, /id="app-update-history" hidden/);
});
test("late download polling never reopens completed or cancelled update tasks", () => {
  assert.equal(shouldAcceptUpdatePoll(status("downloading"), status("downloading"), 3, 3, true), true);
  for (const phase of ["ready", "failed", "cancelled", "installing"]) assert.equal(shouldAcceptUpdatePoll(status(phase), status("downloading"), 3, 3, true), false);
  assert.equal(shouldAcceptUpdatePoll(status("downloading"), status("downloading"), 2, 3, true), false);
  assert.equal(shouldAcceptUpdatePoll(status("downloading"), status("downloading"), 3, 3, false), false);
});
