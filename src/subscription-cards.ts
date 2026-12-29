import { formatLocale, localizeText, message } from "./i18n";
import type { OpenAiPolicyTask, SubscriptionOverview, SubscriptionUsage, SubscriptionStatus, ProfileRecord } from "./types";

// A delayed full-page read must not replace a newer background quota event.
export function newestSubscriptionStatus(previous: SubscriptionStatus | null | undefined, incoming: SubscriptionStatus | null | undefined) {
  if (!previous) return incoming;
  if (!incoming) return previous;
  const time = (status: { requestStartedAt?: string | null; checkedAt?: string | null } | null | undefined) => {
    const value = Date.parse(status?.requestStartedAt ?? status?.checkedAt ?? "");
    return Number.isFinite(value) ? value : -Infinity;
  };
  const latest = time(previous) > time(incoming) ? previous : incoming;
  if (!previous.config && !previous.quota && !incoming.config && !incoming.quota) return latest;
  return { ...latest,
    config: time(previous.config) > time(incoming.config) ? previous.config : incoming.config ?? previous.config,
    quota: time(previous.quota) > time(incoming.quota) ? previous.quota : incoming.quota ?? previous.quota,
  };
}

const escape = (value: unknown) => String(value ?? "").replace(/[&<>"']/g, (char) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[char]!);
const byteValue = (value: unknown): number | null => typeof value === "number" && Number.isSafeInteger(value) && value >= 0 ? value : null;

let quotaFormats: ReturnType<typeof createQuotaFormats> | undefined;
function createQuotaFormats(locale: string) {
  return {
    locale,
    bytes: new Intl.NumberFormat(locale, { maximumFractionDigits: 0 }),
    scaled: new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }),
    percent: new Intl.NumberFormat(locale, { style: "percent", maximumFractionDigits: 0 }),
    date: new Intl.DateTimeFormat(locale, { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hour12: false }),
    fullDate: new Intl.DateTimeFormat(locale, { year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hour12: false }),
    dateOnly: new Intl.DateTimeFormat(locale, { year: "numeric", month: "2-digit", day: "2-digit" }),
    time: new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit", hourCycle: "h23" }),
    day: new Intl.RelativeTimeFormat(locale, { numeric: "auto" }),
  };
}
function quotaNumberFormats() {
  const locale = formatLocale();
  if (!quotaFormats || quotaFormats.locale !== locale) quotaFormats = createQuotaFormats(locale);
  return quotaFormats;
}

export function subscriptionBytes(value: unknown): string {
  const bytes = byteValue(value);
  if (bytes === null) return "—";
  if (bytes === 0) return "0 B";
  const units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
  const unit = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  return `${(unit > 0 ? quotaNumberFormats().scaled : quotaNumberFormats().bytes).format(bytes / 1024 ** unit)} ${units[unit]}`;
}

export function subscriptionDate(value: string | null | undefined): string {
  if (!value) return "尚未记录";
  const date = new Date(value);
  return Number.isFinite(date.getTime()) ? quotaNumberFormats().date.format(date) : "尚未记录";
}

export function describeSubscriptionUsage(usage: SubscriptionUsage | null | undefined, now = Date.now()) {
  const upload = byteValue(usage?.uploadBytes), download = byteValue(usage?.downloadBytes);
  const total = byteValue(usage?.totalBytes);
  const used = upload !== null && download !== null ? byteValue(upload + download) : null;
  const quota = total !== null && total > 0 ? total : null;
  const percent = used !== null && quota !== null ? used / quota * 100 : null;
  const expiry = byteValue(usage?.expiresAt);
  const expiryDate = expiry !== null && expiry > 0 ? new Date(expiry * 1000) : null;
  const validExpiry = expiryDate && Number.isFinite(expiryDate.getTime()) ? expiryDate : null;
  const expired = Boolean(validExpiry && validExpiry.getTime() <= now);
  const exhausted = used !== null && quota !== null && used >= quota;
  const remaining = used !== null && quota !== null ? Math.max(0, quota - used) : null;
  return {
    upload, download, total, used, quota, percent, remaining, expired, exhausted,
    progress: percent === null ? null : Math.max(0, Math.min(100, percent)),
    expiryDate: validExpiry,
    expires: validExpiry ? quotaNumberFormats().fullDate.format(validExpiry) : "服务商未提供有效时间",
    state: exhausted ? "额度已用尽" : percent !== null && percent >= 90 ? "额度即将用尽" : used === null || quota === null ? "用量信息不完整" : "剩余流量",
  };
}

function subscriptionNotices(status: SubscriptionStatus | null | undefined, hasUsage: boolean) {
  const config = status?.config, quota = status?.quota;
  const legacyError = !config ? status?.legacyLastError ?? (!quota ? status?.lastError : null) : null;
  const configFailure = Boolean(config?.lastError);
  const quotaFailure = Boolean(quota?.lastError);
  const heading = configFailure && quotaFailure ? "配置和用量更新未完成"
    : configFailure ? "订阅配置更新未完成"
      : legacyError ? "上次订阅检查未完成"
        : quotaFailure ? "用量信息暂未更新" : null;
  const paths: Record<string, string> = {serylane: '经 Serylane 当前核心', direct: '直连', local_proxy: '经指定本地代理'};
  const detail = (observation: NonNullable<SubscriptionStatus['config']>) => {
    const parts = [paths[observation.path ?? '']];
    if (observation.attempts) parts.push(`已请求 ${observation.attempts} 次`);
    if (observation.elapsedMs) parts.push(`耗时 ${(observation.elapsedMs / 1000).toFixed(1)} 秒`);
    return parts.filter(Boolean).join(' · ');
  };
  const configDetail = configFailure && config ? detail(config) : "";
  const markup = [config?.lastError ? `<p class="subscription-alert is-error"><!--i18n:ui-a3f4d801b3488f-->订阅配置更新未完成 · ${escape(config.lastError)}${configDetail ? `<br><small>${escape(configDetail)}</small>` : ""}</p>` : '',
    quota?.lastError ? `<p class="subscription-alert"><!--i18n:ui-a7164c4be2cacb-->用量信息暂未更新${hasUsage ? " · 保留上次记录" : ""}。${escape(quota.lastError)}</p>` : '',
    legacyError ? `<p class="subscription-alert"><!--i18n:ui-d43ec27ec76fef-->上次订阅检查未完成 · ${escape(legacyError)}（旧版记录，未区分配置与用量）</p>` : '',
  ].join('');
  return { heading, tone: configFailure ? "error" : heading ? "warning" : null, markup };
}

export function subscriptionRecommendationRanks(subscriptions: SubscriptionOverview[], now: number): Map<string, number> {
  const candidates = subscriptions.flatMap(subscription => {
    const { profile, status, latestMetadata } = subscription;
    const policy = profile.openaiPolicy;
    if (!policy.enabled || !(policy.benchmarkVersion >= 2) || profile.routingMode !== "rule") return [];
    const usage = describeSubscriptionUsage(status?.usage ?? latestMetadata?.usage, now);
    if (usage.expired || usage.exhausted) return [];
    const best = Math.max(...policy.selectedNodes.flatMap(node => typeof node.qualityScore === "number" && Number.isFinite(node.qualityScore) ? [node.qualityScore] : []));
    return Number.isFinite(best) ? [{ id: profile.id, best, independentBackup: policy.independentBackup === true }] : [];
  }).sort((a, b) => b.best - a.best || a.id.localeCompare(b.id));

  // Fixed score bands against each cluster leader keep the comparator transitive.
  const ranks = new Map<string, number>();
  let start = 0;
  while (start < candidates.length) {
    let end = start + 1;
    while (end < candidates.length && candidates[start].best - candidates[end].best <= 3) end++;
    const band = candidates.slice(start, end).sort((a, b) => Number(b.independentBackup) - Number(a.independentBackup));
    for (const candidate of band) ranks.set(candidate.id, ranks.size + 1);
    start = end;
  }
  return ranks;
}

// Row data and its optional details share one keyed tbody. The order never implies selection.
const text = (value: string) => escape(localizeText(value));
const label = (id: string, fallback: string, name?: string) =>
  escape(message(id, name === undefined ? undefined : { name }) ?? fallback);
const notProvided = () => text("未提供");

export function subscriptionUpdatedLabel(value: string | null | undefined, now: number): string {
  const ms = value ? Date.parse(value) : NaN;
  if (!Number.isFinite(ms)) return localizeText("尚未记录");
  const date = new Date(ms), today = new Date(now), yesterday = new Date(now);
  yesterday.setDate(yesterday.getDate() - 1);
  const day = date.toDateString() === today.toDateString() ? 0 : date.toDateString() === yesterday.toDateString() ? -1 : null;
  if (day === null) return subscriptionDate(value);
  const formats = quotaNumberFormats();
  return formats.day.format(day, "day") + " " + formats.time.format(date);
}

export function subscriptionTableMarkup(rows: string): string {
  return `<table class="subscription-table" aria-labelledby="subscription-list-title" data-render-key="subscription-table">
    <thead><tr>
      <th scope="col" class="sub-name-col">${text("订阅名称")}</th>
      <th scope="col" class="sub-nodes-col">${text("节点")}</th>
      <th scope="col" class="sub-usage-col">${label("ui-sub-table-usage", "流量用量")}</th>
      <th scope="col" class="sub-expiry-col">${text("到期时间")}</th>
      <th scope="col" class="sub-updated-col">${text("最近更新")}</th>
      <th scope="col" class="sub-actions-col">${label("ui-sub-table-actions", "操作")}</th>
    </tr></thead>${rows}</table>`;
}

const refreshIcon = '<svg aria-hidden="true" focusable="false" viewBox="0 0 24 24"><path d="M20 5v5h-5"/><path d="M20 10a8 8 0 1 0 .1 4"/></svg>';
const moreIcon = '<svg aria-hidden="true" focusable="false" viewBox="0 0 24 24" fill="currentColor"><circle cx="5" cy="12" r="1.7"/><circle cx="12" cy="12" r="1.7"/><circle cx="19" cy="12" r="1.7"/></svg>';

export function subscriptionRowMarkup(subscription: SubscriptionOverview, task: OpenAiPolicyTask | null, now = Date.now(), refreshing = false, recommendationRank?: number, expanded = false, activatingId: string | null = null, deferDetails = false): string {
  const { profile, summary, latestMetadata, latestValidation, status } = subscription;
  const usageData = status?.usage ?? latestMetadata?.usage;
  const usage = describeSubscriptionUsage(usageData, now);
  const sampleAt = status?.usageUpdatedAt ?? (latestMetadata?.usage ? subscription.latestFetchedAt : null);
  const usageCheckedAt = status?.quota?.checkedAt ?? (!status?.config && !status?.quota ? status?.checkedAt : null);
  const noCurrentSample = Date.parse(usageCheckedAt ?? "") > Date.parse(sampleAt ?? "");
  const host = profile.source.type === "remote_subscription" ? profile.source.host : "远程订阅";
  const taskForProfile = task?.profileId === profile.id;
  const generating = Boolean(taskForProfile && task?.running);
  const failed = Boolean(taskForProfile && !task?.running && task?.phase === "failed");
  const taskProgress = generating ? ` ${task!.completed}/${task!.total || "—"}` : "";
  const policyText = generating ? `正在生成灾备${taskProgress}` : failed ? "上次灾备生成失败" : profile.openaiPolicy.enabled ? `OpenAI 灾备 · ${profile.openaiPolicy.selectedNodes.length} 个节点` : "未启用 OpenAI 灾备";
  const configuration = !latestValidation ? "尚未验证配置" : latestValidation.valid ? "配置校验通过" : "配置校验未通过";
  const mode = profile.routingMode === "global" ? "全局" : profile.routingMode === "direct" ? "直连" : "规则";
  const warning = usage.expired || (usage.percent !== null && usage.percent >= 90);
  const usageNote = !usageData ? "刷新订阅以获取用量。服务商未提供的字段显示为 —。" : noCurrentSample ? "本次检查未获取新用量，保留上次采样。" : "每 5 分钟直接检查订阅用量。用量更新与配置更新独立。";
  const notices = subscriptionNotices(status, Boolean(usageData));
  const observation = notices.heading ?? (noCurrentSample ? "用量沿用上次采样" : sampleAt ? `用量采样 ${subscriptionDate(sampleAt)}` : usageData ? "尚无用量采样时间" : "流量信息未提供");
  const observationTone = notices.tone ?? (noCurrentSample ? "warning" : null);
  const remaining = usageData ? usage.state === "剩余流量" ? `剩余 ${subscriptionBytes(usage.remaining)}` : usage.state : "";
  const id = escape(profile.id), name = escape(profile.displayName);
  const detailId = "sub-details-" + encodeURIComponent(profile.id);
  const activating = activatingId === profile.id;
  const blocked = refreshing || activating;
  const button = (action: string, caption: string, extra = "") => `<button type="button" class="button button-quiet${action === "delete" ? " button-danger" : ""}" data-subscription-action="${action}" data-profile-id="${id}" ${blocked ? "disabled" : extra}>${text(caption)}</button>`;
  const recommendation = recommendationRank ? `<span class="subscription-recommendation-rank" title="${escape(localizeText(`上次筛选 AI 推荐第 ${recommendationRank} 名`))}">${recommendationRank}.</span>` : "";
  const refreshLabel = refreshing ? text("刷新中…") : label("ui-sub-table-refresh", `刷新 ${profile.displayName}`, profile.displayName);
  const moreLabel = label("ui-sub-table-more", `${profile.displayName}：详情与更多操作`, profile.displayName);
  const activateLabel = activating ? label("ui-sub-table-applying", "选用中…") : text(subscription.active ? "已选用" : "选用");
  const used = subscriptionBytes(usage.used), total = subscriptionBytes(usage.quota);
  const usedUnit = used.lastIndexOf(" ");
  const compactUsed = usedUnit > 0 && used.slice(usedUnit) === total.slice(total.lastIndexOf(" ")) ? used.slice(0, usedUnit) : used;
  const allowance = usage.used === null && usage.quota === null ? notProvided()
    : `${usage.used === null ? "—" : escape(compactUsed)} / ${usage.quota === null ? text("额度未提供") : escape(total)}`;
  const percent = usage.percent === null ? null : quotaNumberFormats().percent.format(usage.percent / 100);
  const progress = usage.progress === null ? "" : `<div class="sub-progress"><div class="subscription-usage-track" role="progressbar" aria-label="${label("ui-sub-table-usage", "流量用量")}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${usage.progress.toFixed(2)}" aria-valuetext="${escape(percent)}"><span style="width:${usage.progress.toFixed(2)}%"></span></div><span>${escape(percent)}</span></div>`;
  const expiry = usage.expiryDate ? escape(quotaNumberFormats().dateOnly.format(usage.expiryDate)) : notProvided();
  const notice = observationTone ? observation : usage.expired ? "到期时间 · 已到期" : usage.exhausted ? "额度已用尽" : null;
  return `<tbody data-render-key="sub:${id}" data-subscription-group="${id}">
    <tr class="subscription-row${subscription.active ? " is-active" : ""}${warning ? " has-warning" : ""}" data-subscription-id="${id}" tabindex="0"${subscription.active ? ' aria-current="true"' : ''}>
      <th scope="row" class="sub-name-col"><div class="sub-name-line">${recommendation}<span class="subscription-name" title="${name}" dir="auto">${name}</span></div>
        ${profile.openaiPolicy.autoMaintain ? `<small class="sub-auto">${text("自动维护")}</small>` : ""}
        ${notice ? `<small class="subscription-observation is-${observationTone ?? "warning"}" title="${escape(localizeText(notice))}">${text(notice)}</small>` : ""}
      </th>
      <td class="sub-nodes-col">${summary?.nodeCount ?? "—"}</td>
      <td class="sub-usage-col"><div class="sub-allowance">${allowance}</div>${progress}</td>
      <td class="sub-expiry-col${usage.expired ? " is-expired" : ""}">${expiry}</td><td class="sub-updated-col">${escape(subscriptionUpdatedLabel(subscription.latestFetchedAt, now))}</td>
      <td class="sub-actions-col"><div class="subscription-quick-actions">
        <button type="button" class="button button-quiet sub-activate" title="${activateLabel}" data-subscription-action="activate" data-profile-id="${id}" ${subscription.active ? "disabled" : ""} ${!subscription.active && (activatingId || refreshing) ? 'aria-disabled="true"' : ""} ${activating ? 'aria-busy="true"' : ""}>${activateLabel}</button>
        <button type="button" class="button sub-icon sub-refresh" data-subscription-action="refresh" data-profile-id="${id}" aria-label="${refreshLabel}" title="${refreshLabel}" ${blocked ? 'aria-disabled="true"' : ''} ${refreshing ? 'aria-busy="true"' : ''}>${refreshIcon}</button>
        <button type="button" class="button sub-icon sub-more" data-subscription-action="more" data-profile-id="${id}" aria-label="${moreLabel}" title="${moreLabel}" aria-expanded="${expanded}" aria-controls="${detailId}">${moreIcon}</button>
      </div></td>
    </tr>
    <tr class="sub-details-row" id="${detailId}"${expanded ? "" : " hidden"}><td colspan="6">${deferDetails && !expanded ? "" : `<div class="subscription-more-body">
        <div class="sub-detail-status"><strong>${name}</strong><span>${text(observation)}</span></div>
        <dl class="subscription-detail-facts">
          <div><dt>${text("套餐流量")}</dt><dd>${text("已用")} <strong>${escape(used)}</strong> / ${usage.quota === null ? text("额度未提供") : escape(total)}${remaining ? " · " + text(remaining) : ""}</dd></div>
          <div><dt>${text("到期时间")}</dt><dd>${text(usage.expires)}</dd></div>
          <div><dt>${text("最近更新")}</dt><dd>${text(subscriptionDate(subscription.latestFetchedAt))}</dd></div>
          <div><dt>${text("节点")}</dt><dd>${summary?.nodeCount ?? "—"} · ${text(mode + "模式")}</dd></div>
        </dl>
        ${notices.markup}
        <dl class="subscription-detail-facts">
          <div><dt><!--i18n:ui-7c4b9fed3f6961-->订阅来源</dt><dd><!--i18n:ui-3b1456c2f5ba41-->${escape(host)} · 凭据已隐藏</dd></div>
          <div><dt><!--i18n:ui-5c08da81dc7a89-->配置状态</dt><dd>${text(configuration)}${summary ? ` · ${summary.nodeCount} 节点 · ${summary.proxyProviderCount} 提供器` : ""}</dd></div>
          <div><dt><!--i18n:ui-9e07e3c0532d49-->上传</dt><dd>${subscriptionBytes(usage.upload)}</dd></div>
          <div><dt><!--i18n:ui-4673a230616561-->下载</dt><dd>${subscriptionBytes(usage.download)}</dd></div>
          <div><dt><!--i18n:ui-e8d09f5882fc03-->用量采样</dt><dd>${sampleAt ? subscriptionDate(sampleAt) : "尚无采样"}</dd></div>
          <div><dt><!--i18n:ui-f705376719935d-->最近用量检查</dt><dd>${subscriptionDate(usageCheckedAt)}</dd></div>
          <div><dt><!--i18n:ui-1d27f02ed278eb-->配置文件</dt><dd><!--i18n:ui-c1331c9ab08e23-->${subscriptionBytes(latestMetadata?.bytes)} · ${subscription.revisionCount} 个版本</dd></div>
          <div><dt><!--i18n:ui-7d6a8ae0450f99-->灾备状态</dt><dd>${text(policyText)}${failed ? ` · ${escape(task?.error ?? "请重试")}` : ""}</dd></div>
        </dl>
        <p class="subscription-usage-note">${text(usageNote)}</p>
        <div class="toolbar">${button(generating ? "openai-cancel" : "openai-generate", generating ? `停止生成${taskProgress}` : profile.openaiPolicy.enabled ? "重新生成灾备" : "OpenAI 灾备", task?.running && !taskForProfile ? "disabled" : "")}${button("edit", "编辑信息")}${button("versions", "版本")}${button("delete", "删除")}</div>
      </div>`}</td></tr>
  </tbody>`;
}

// The subscription response is the authority for remote profiles; local YAML is independent.
export function synchronizedProfiles(profiles: ProfileRecord[], subscriptions: SubscriptionOverview[]): ProfileRecord[] {
  return [...subscriptions.map(entry => entry.profile), ...profiles.filter(profile => profile.source.type !== "remote_subscription")];
}
