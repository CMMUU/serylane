// Included only in a disposable instrumented runner build.
import { invoke } from "@tauri-apps/api/core";

(async () => {
  const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
  let stage = 1;
  try {
    // Hidden WebViews can load before the GPUI window draws its first frame.
    let pass = 0;
    for (let i = 0; i < 200 && !pass; i++) {
      pass = await invoke("qa_pass");
      if (!pass) await wait(200);
    }
    if (![1, 2, 3, 4].includes(pass)) throw Error();
    const expected = pass % 2 === 1 ? "dark" : "light";
    for (let i = 0; i < 180 && !document.querySelector("#overview-go-subscriptions"); i++) await wait(200);
    document.querySelector("#overview-go-subscriptions").click();
    stage = 2;
    const sub = (await invoke("list_subscriptions")).find(s => s.active);
    const current = await invoke("get_active_profile");
    if (!sub.active || sub.profile.id !== current.profile.id ||
        current.profile.displayName !== "test" || current.profile.source.host !== "example.invalid" ||
        current.summary.nodeCount !== 1 || current.revisions.length !== 2) throw Error();
    stage = 3;
    const rules = await invoke("get_user_rules");
    if (rules.rules[0].rule !== "DOMAIN,example.invalid,DIRECT" ||
        !rules.rules[0].enabled || rules.history.length !== 1) throw Error();
    const selection = await invoke("get_manual_outbound");
    if (selection.activeProfileId !== current.profile.id) throw Error();
    if (pass <= 2) {
      if (!selection.legacySelection || rules.targets.length !== 0 || !rules.warnings.length) throw Error();
    } else {
      if (selection.legacySelection || !rules.targets.includes("QA") || !rules.targets.includes("node")) throw Error();
      const checked = await invoke("validate_user_rules", {rules: rules.rules});
      if (!checked.valid || checked.errors.length || checked.normalizedRules[0].rule !== rules.rules[0].rule) throw Error();
    }
    stage = 4;
    const row = () => document.querySelector('[data-subscription-id="' + sub.profile.id + '"][aria-current="true"]');
    for (let i = 0; i < 200 && (!row()?.getClientRects().length || document.hidden); i++) await wait(200);
    if (!row()?.getClientRects().length || document.hidden) throw Error();
    row().querySelector('[data-subscription-action="more"]').click();
    stage = 5;
    const settings = await invoke("get_settings");
    if (settings.theme !== expected || settings.autoCheckUpdates) throw Error();
    if (pass % 2 === 1) {
      const saved = await invoke("update_settings", {settings: {...settings, theme: "light"}});
      if (saved.theme !== "light") throw Error();
    }
    stage = 0;
  } finally {
    await invoke("qa_finish", {stage});
  }
})();
