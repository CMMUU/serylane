import { applyAppLocale, prepareAppLocale, formatLocale, initialLocale, localeOptions, message, observeLocalizedMarkup, setLocalizedDate, setPlainText, setLocalizedText, localizeText, setMessage, sourceText } from "./i18n";
import { appLifecycle, type LifecycleSnapshot } from "./app-lifecycle";
import { PageReads } from "./read-coordinator";
import { stableMarkup } from "./stable-dom";
import { mountProfileWindow, mountSubscriptionWindow } from "./subscription-window";
import { createDiagnostics, diagnosticRowsMarkup } from "./diagnostics";
import { createAiHealth, aiHealthMarkup } from "./ai-health";
import { mountSubscriptionEditor } from "./subscription-editor";
import { InteractionSession } from "./interaction-session";
import { mountNodeTest, testProgressGate, type NodeTestScope } from "./node-test";
import { observeSubscriptionTask, taskDescription, downloadOptions, type SubscriptionTask, type DownloadOptions } from "./subscription-task";
import "./styles.css";
import "./connection-feedback.css";
import { connectionFeedbackMarkup, mountConnectionFeedback, friendlyError } from "./connection-feedback";
import "./desktop-theme.css";
import "./local-routing.css";
import "./subscription-cards.css";
import "./node-selection.css";
import "./manual-outbound.css";
import { manualOutboundMarkup, mountManualOutbound, nodeGridMarkup, type ManualOutboundState } from "./manual-outbound";
import { aiNodeBlockReason, aiRecoveryMarkup, pausedManualNode, isConfirmedAiChoice, generalGroups, currentNodeMarkup, nodeSelectionMarkup, openAiRecommendations, openAiRecommendationMarkup, type ProxyMap } from "./node-selection";
import { mountOpenAiCosts, openAiCostsMarkup } from "./openai-costs";
import { subscriptionRowMarkup, subscriptionTableMarkup, subscriptionRecommendationRanks, newestSubscriptionStatus, synchronizedProfiles } from "./subscription-cards";
import { subscriptionImportMarkup, subscriptionNetworkMarkup, describeSubscriptionImport } from "./subscription-import";
import { NAV_ITEMS, navigationMarkup, type ViewName } from "./ui";
import { mountOverview } from "./preview-overview";
import { preferencesMarkup } from "./settings-view";
import { mountLogs } from "./log-view";
import { installContinuousScrolling } from "./scrolling";
import { sessionResumePresentation, canStopSession, startupModeFromSettings, startupModeSettings, startupModeHelp, startupRegistrationPresentation, type StartupMode } from "./session-resume";
import { canStartRuntime, networkToggleIntent, type RuntimeStartMode } from "./runtime-start";
import { proxyPresentation, type ProxyActivity } from "./proxy-state";
import { prepareTunForStart } from "./tun-preflight";
import { type ProxyControlRequest, type ProxyControlSnapshot, api, errorMessage, revisionLabel } from "./api";
import { backgroundUpdateVersion, describeAppUpdate, updateSourceLabel, shouldAcceptUpdatePoll } from "./app-update";
import { listen } from "@tauri-apps/api/event";
import { mountRuleManager, ruleManagerMarkup } from "./rule-manager";
import { mountDomainRouting, domainRoutingMarkup, type DomainRouteState } from "./domain-routing";
import { syncProxyCompatibilityPlatform, proxyCompatibilityMarkup } from "./program-proxy";
import {
  ThemeController,
  isThemePreference,
  themeColorScheme,
} from "./theme";
import type { ThemePreference, ThemeSnapshot } from "./theme";
import type {
  ConnectionFeedback,
  AppInfo,
  AppLocale,
  AppSettings,
  AppUpdateInfo,
  AppUpdateStatus,
  BinaryInfo,
  CurrentNodeDetails,
  GlobalTrafficSnapshot,
  NetworkMode,
  NetworkSafetyReport,
  OpenAiPolicyTask,
  ProfileDetails,
  ProfileRecord,
  RuntimeStatus,
  RouteSnapshot,
  SessionResumeStatus,
  StartupStatus,
  SystemProxyStatus,
  SubscriptionOverview,
  TunHelperStatus,
} from "./types";

const continuousScrolling = installContinuousScrolling();
window.addEventListener("pagehide", () => continuousScrolling.dispose(), { once: true });

const sampleProfile = `mixed-port: 7890
mode: rule
log-level: info
ipv6: false
proxies:
  - name: 本地 SOCKS5 示例
    type: socks5
    server: 127.0.0.1
    port: 1080
proxy-groups:
  - name: PROXY
    type: select
    proxies:
      - 本地 SOCKS5 示例
      - DIRECT
rules:
  - DOMAIN-SUFFIX,example.com,PROXY
  - MATCH,DIRECT
dns:
  enable: true
  enhanced-mode: fake-ip
  nameserver:
    - 1.1.1.1
    - 8.8.8.8
`;

const store: {
  view: ViewName;
  manualOutbound: ManualOutboundState | null;
  appInfo: AppInfo | null;
  appUpdate: AppUpdateInfo | null;
  settings: AppSettings | null;
  binary: BinaryInfo | null;
  runtime: RuntimeStatus | null;
  systemProxy: SystemProxyStatus | null;
  tunHelper: TunHelperStatus | null;
  profiles: ProfileRecord[];
  subscriptions: SubscriptionOverview[];
  activeProfile: ProfileDetails | null;
  selectedProfile: ProfileDetails | null;
  proxies: Record<string, unknown> | null;
  proxySnapshotRuntime: string | null;
  rules: Record<string, unknown> | null;
  connections: Record<string, unknown> | null;
  openAiTask: OpenAiPolicyTask | null;
  nodeDetails: CurrentNodeDetails | null;
  networkSafety: NetworkSafetyReport | null;
  globalTraffic: GlobalTrafficSnapshot | null;
} = {
  view: "overview",
  manualOutbound: null,
  appInfo: null,
  appUpdate: null,
  settings: null,
  binary: null,
  runtime: null,
  systemProxy: null,
  tunHelper: null,
  profiles: [],
  subscriptions: [],
  activeProfile: null,
  selectedProfile: null,
  proxies: null,
  proxySnapshotRuntime: null,
  rules: null,
  connections: null,
  openAiTask: null,
  nodeDetails: null,
  networkSafety: null,
  globalTraffic: null,
};

const pageReads = new PageReads();
let baseLoading = false;
let connectionDisplayLimit = 200, ruleDisplayLimit = 200;
let nodeListKey = "";
const nodeLimits = new Map<string, number>();
const closingConnections = new Set<string>();
function dataContext(): string {
  return [runtimeMutationRevision, store.activeProfile?.profile.id, store.activeProfile?.profile.activeRevisionId, store.manualOutbound?.revision, store.runtime?.phase, store.runtime?.pid].join('/');
}
function pageContext(): string { return `${viewNavigationRevision}/${dataContext()}`; }
function nodeSelectionContext(): string {
  return JSON.stringify([dataContext(), store.runtime?.startedAt, store.activeProfile?.profile.routingMode, store.manualOutbound?.mode]);
}
function runningProxyIdentity(): string | null {
  const runtime = store.runtime;
  return runtime?.phase === "running" ? JSON.stringify([runtime.pid, runtime.startedAt]) : null;
}
function currentAiProxySnapshot() {
  const identity = runningProxyIdentity();
  return identity && store.proxySnapshotRuntime === identity ? store.proxies : null;
}
function currentNodeSelection() {
  return nodeSelectionPending?.context === nodeSelectionContext() ? nodeSelectionPending : null;
}
function nodeSelectionButtonAttributes(loading: boolean, blocked: boolean): string {
  return `data-node-action-loading aria-busy="${loading}" ${loading || blocked ? 'disabled' : ''}`;
}
function pageRead(key: string, selector: string, operation: (current: () => boolean) => Promise<void>) {
  const context = pageContext();
  return pageReads.run(key, context, async () => {
    const current = () => context === pageContext();
    if (!current()) return;
    const button = document.querySelector<HTMLButtonElement>(selector);
    const label = button ? sourceText(button) : "";
    if (button) { button.disabled = true; setLocalizedText(button, '正在刷新…'); button.setAttribute('aria-busy', 'true'); }
    try { await operation(current); }
    catch (error) { if (current()) toast(errorMessage(error), 'error'); }
    finally { if (button) { button.disabled = false; setLocalizedText(button, label); button.removeAttribute('aria-busy'); } }
  });
}

const app = document.querySelector<HTMLDivElement>("#app");
if (!app) throw new Error("#app not found");
app.hidden = true;
const appIconUrl = new URL("../assets/brand/app-icon-128.png", import.meta.url).href;
let subscriptionImporting = false;
let subscriptionImportTaskId: string | null = null;
const subscriptionTasks = new Map<string, SubscriptionTask>();
const subscriptionCancellationPending = new Set<string>();
let subscriptionDraftInitialized = false;
let subscriptionActivationExplicit = false;
let subscriptionActivationReconciled = false;
let subscriptionDialogRevision = 0;
let subscriptionImportRevision = 0;
let viewNavigationRevision = 0;
const subscriptionRefreshing = new Set<string>();
let subscriptionActivating: string | null = null;
let openAiTaskFinishedAt: string | null = null;
let networkModeSwitching = false;
let runtimeActionInFlight = false;
let proxyControlSnapshot: ProxyControlSnapshot | null = null;
let staleNetworkProjectionSerial = 0;
const proxyControlsPending = () => Boolean(proxyControlSnapshot?.busy);
let runtimeActivity: ProxyActivity | null = null;
let proxyReadIssue = '';
let proxyStopIssue = '';
let verifiedIngress: DomainRouteState['ingress'] | null = null;
let domainRouteChanging = false;
let manualModeSwitching = false;
const nodeDetailsSession = new InteractionSession();
let nodeDetailsReturnFocus: HTMLElement | null = null;
let nodeDetailsGroup: string | null = null;
function nodeDetailsContext(group: string): string {
  return JSON.stringify([store.view, group, store.activeProfile?.profile.id, store.activeProfile?.profile.activeRevisionId,
    store.manualOutbound?.revision, store.runtime?.phase, store.runtime?.pid, store.runtime?.startedAt, runtimeMutationRevision]);
}
function invalidateNodeDetailsContext() {
  if (nodeDetailsGroup && !nodeDetailsSession.isCurrent(nodeDetailsContext(nodeDetailsGroup))) closeNodeDetails();
}
let nodeSelectionBusy = false;
type NodeSelectionPending = { context: string; group: string; node: string | null; phase: "write" | "verify" };
let nodeSelectionPending: NodeSelectionPending | null = null;
let aiNodeDraft: { context: string; node: string } | null = null;
let proxySelectionReadRevision = 0;
let proxyReadSequence = 0;
let proxyPolling = false;
let overviewGroup = "";
let overviewProfile = "";
let overviewNodeDetails: Record<string, CurrentNodeDetails> = {};
let proxyReadError = "";
let runtimeMutationRevision = 0;
let runtimeReadSequence = 0;
let baseReadSequence = 0;
let settingsSaving = false;
let appUpdateChecking = false;
let appUpdateStatus: AppUpdateStatus = { phase: "idle", info: null, downloadedBytes: 0, totalBytes: 0, error: null };
let appUpdateActionBusy = false;
let appUpdatePollBusy = false;
let appUpdateOperationId = 0;
let appUpdateReadRevision = 0;
let startedAutoDownload: string | undefined;
const dismissedUpdateVersions = new Set<string>();
let displayedUpdateVersion: string | null = null;
let appearanceFeedback = "";
let sessionResumeStatus: SessionResumeStatus | null = null;
let sessionResumeRevision = 0;
let sessionResumeReadBusy = false;
let sessionResumeReadAgain = false;
let startupStatus: StartupStatus | null = null;
let startupRepairBusy = false;
// An asynchronous refresh must not overwrite an unsaved startup-mode choice.
let startupModeDraft: StartupMode | null = null;
const OPENAI_GROUP_NAME = "🤖 OpenAI 自动灾备";
document.documentElement.dataset.view = store.view;

app.innerHTML = `
  <div class="app-shell">
    <aside class="sidebar">
      <div class="brand">
        <div class="brand-mark"><img src="${appIconUrl}" alt="" width="40" height="40" /></div>
        <div><strong>Serylane</strong><span><!--i18n:ui-4597b50b7c9a7a-->轻量稳定代理客户端</span></div>
      </div>
      <nav class="nav-list" aria-label="主导航" data-i18n-aria-label="ui-9bae680405099f">${navigationMarkup}</nav>
      <div class="sidebar-footer">
        <div class="sidebar-runtime-status">
          <span class="status-dot" id="sidebar-status-dot"></span>
          <span id="sidebar-status"><!--i18n:ui-de6eb56d1004c2-->代理核心 · 未读取</span>
        </div>
        <div class="global-traffic-compact" id="global-traffic-compact" aria-label="全局实时流量" data-i18n-aria-label="ui-4d283fbd492ab8">
          <span class="traffic-upload"><b><!--i18n:ui-9e07e3c0532d49-->上传</b><strong id="global-upload-rate">—</strong></span>
          <span class="traffic-download"><b><!--i18n:ui-4673a230616561-->下载</b><strong id="global-download-rate">—</strong></span>
        </div>
      </div>
      <button class="sidebar-version" id="sidebar-version-link" type="button"
        title="软件更新" data-i18n-title="ui-651f274470153a" aria-labelledby="sidebar-version sidebar-update-label">
        <span id="sidebar-version"></span><span class="sidebar-update-dot" id="sidebar-update-dot" hidden aria-hidden="true"></span>
        <span class="visually-hidden" id="sidebar-update-label"></span>
      </button>
    </aside>
    <main class="main-content">
      <header class="topbar" aria-label="应用状态与全局控制" data-i18n-aria-label="ui-28f29edbfaa3f4">
        <div class="page-heading"><h1 id="page-title"><!--i18n:ui-fea405f9b01d14-->概览</h1><p class="page-subtitle"><!--i18n:ui-9434c6acda888d-->AI 工具与自定义域名的独立出口</p><div class="application-status-meta"><span id="application-profile-state"><!--i18n:ui-99b5e36f4c7406-->未选择订阅</span><span id="application-mode-state"><!--i18n:ui-3e719c15585310-->本地端口</span></div></div>
        <div class="topbar-actions">
          <span class="core-toolbar-label"><!--i18n:ui-eb67cd43436ddc-->代理核心</span>
          <div class="global-secondary-actions">
            <span class="platform-chip" id="platform-chip"><!--i18n:ui-0324908b2f302e-->检测平台中</span>
            <button class="button status-mode-button" id="global-system-proxy" type="button" aria-pressed="false"><!--i18n:ui-24bbc60c5fb3b1-->系统代理</button>
            <button class="button status-mode-button" id="global-tun" type="button" aria-pressed="false"><!--i18n:ui-ba32107029d76d-->TUN 模式</button>
            <button class="button status-mode-button global-route-button" id="global-domain-route" type="button" aria-pressed="false" disabled><!--i18n:ui-b9670c85a4ab93-->路由</button>
            <button class="button button-quiet" id="global-refresh"><!--i18n:ui-aee88743413144-->刷新</button>
          </div>
          <div class="header-runtime" aria-live="polite"><span class="application-status-dot" id="application-status-dot"></span><strong id="application-runtime-state"><!--i18n:ui-2d1341db7717c6-->正在读取</strong></div>
          <button class="button button-primary" id="global-start" title="使用上次保存的网络模式与选用配置启动" aria-label="按上次方案启动" disabled data-i18n-title="ui-834eaef3b9185f" data-i18n-aria-label="ui-2480f2e8514d0a"><!--i18n:ui-56410fc65314df-->启动</button>
          <button class="button button-danger" id="global-stop" disabled><!--i18n:ui-ca4d973c0b006b-->停止</button>
        </div>
      </header>

      <div class="page-scroll" id="page-scroll" tabindex="0" role="region" aria-labelledby="page-title">
      <aside class="session-resume-notice is-hidden" id="session-resume-notice" role="status" aria-live="polite"><strong id="session-resume-title"></strong><p id="session-resume-message"></p></aside>
      ${connectionFeedbackMarkup}
      <section class="view-stack" id="overview-view">
        <div class="hero-grid">
          <article class="connection-card">
            <div class="section-label"><!--i18n:ui-e46b0272bd6410-->运行状态</div>
            <div class="connection-main">
              <span class="large-status-dot" id="connection-dot"></span>
              <div><h2 id="connection-state"><!--i18n:ui-465c03b272eafb-->读取中</h2><p id="connection-message"><!--i18n:ui-512bf7cd1c1acf-->正在检查内核和配置。</p></div>
            </div>
            <div class="connection-meta">
              <span><!--i18n:ui-a8a88ddbea1594-->核心</span><strong id="runtime-version">—</strong>
              <span>PID</span><strong id="runtime-pid">—</strong>
              <span><!--i18n:ui-148d195e21b05d-->配置</span><strong id="runtime-config">—</strong>
            </div>
          </article>
          <article class="health-card">
            <div class="section-label"><!--i18n:ui-0b5b0c70f8fecb-->网络接管</div>
            <div class="health-row"><span><!--i18n:ui-47a270081ab289-->模式</span><strong id="overview-mode">—</strong></div>
            <div class="health-row"><span><!--i18n:ui-1cf11a4d597ccf-->本地代理</span><strong id="overview-endpoint">—</strong></div>
            <div class="health-row"><span><!--i18n:ui-24bbc60c5fb3b1-->系统代理</span><strong id="overview-system-proxy">—</strong></div>
            <div class="health-row"><span><!--i18n:ui-fa4a65266f9b10-->当前档案</span><strong id="overview-profile">—</strong></div>
          </article>
        </div>
        <article class="panel control-center-panel">
          <div class="control-center-heading">
            <div>
              <div class="section-label"><!--i18n:ui-32814c7894d97f-->网络控制中心</div>
              <h2><!--i18n:ui-c28d2095f8c821-->接管方式与路由策略</h2>
              <p id="control-profile-caption"><!--i18n:ui-97d6a567c2d7e8-->当前订阅：未选择</p>
            </div>
            <span class="control-state-pill" id="control-runtime-pill"><!--i18n:ui-f006455e3baf2b-->已停止</span>
          </div>
          <div class="control-grid">
            <label class="control-tile" for="home-system-proxy">
              <span class="control-icon proxy-icon">S</span>
              <span class="control-copy">
                <strong><!--i18n:ui-24bbc60c5fb3b1-->系统代理</strong>
                <small><!--i18n:ui-7bea73c9e01c75-->让遵循系统代理的应用接入 Mihomo</small>
              </span>
              <span class="toggle-switch">
                <input id="home-system-proxy" type="checkbox" />
                <span class="toggle-track"><span class="toggle-thumb"></span></span>
              </span>
            </label>
            <label class="control-tile" for="home-tun">
              <span class="control-icon tun-icon">T</span>
              <span class="control-copy">
                <strong><!--i18n:ui-ba32107029d76d-->TUN 模式</strong>
                <small><!--i18n:ui-7d1cee2df92bed-->接管更完整的系统 IP 流量</small>
              </span>
              <span class="toggle-switch">
                <input id="home-tun" type="checkbox" />
                <span class="toggle-track"><span class="toggle-thumb"></span></span>
              </span>
            </label>
            <div class="control-tile routing-tile">
              <span class="control-icon routing-icon">R</span>
              <span class="control-copy">
                <strong><!--i18n:ui-dc7f480a173137-->订阅路由</strong>
                <small><!--i18n:ui-36fa1459df4a89-->决定当前订阅如何处理全部连接</small>
              </span>
              <div class="routing-segments" id="home-routing-mode" role="group" aria-label="订阅路由模式" data-i18n-aria-label="ui-e7763ff87de015">
                <button type="button" data-routing-mode="global"><!--i18n:ui-63d6b47116de36-->全局</button>
                <button type="button" data-routing-mode="rule"><!--i18n:ui-1123245d1bed08-->规则</button>
                <button type="button" data-routing-mode="direct"><!--i18n:ui-b06325c5660f0c-->直连</button>
              </div>
            </div>
          </div>
          <p class="control-hint" id="control-hint"><!--i18n:ui-e3f6a98399bce6-->系统代理和 TUN 互斥；切换时应用会自动停止、应用设置并恢复运行。</p>
        </article>
        <article class="panel" id="overview-nodes-panel">
          <div class="panel-heading"><div><h2><!--i18n:ui-6e43056758a0bb-->当前选用节点</h2><p class="node-choice-help"><!--i18n:ui-fccae38db170cd-->按策略组展示所选出口；规则模式下，不同请求可能使用不同节点。</p></div><button class="button button-quiet" id="overview-nodes-refresh"><!--i18n:ui-778b04988d4f68-->刷新节点</button></div>
          <div id="overview-nodes-content"><p class="node-choice-help"><!--i18n:ui-6f621fb64490c7-->启动核心后读取节点信息。</p></div>
        </article>
        <div class="metrics-grid">
          <article class="metric-card"><span><!--i18n:ui-1bc96e670a8e29-->配置档案</span><strong id="metric-profiles">0</strong><small>profiles</small></article>
          <article class="metric-card"><span><!--i18n:ui-2410d860f093b7-->节点</span><strong id="metric-nodes">—</strong><small>active profile</small></article>
          <article class="metric-card"><span><!--i18n:ui-1123245d1bed08-->规则</span><strong id="metric-rules">—</strong><small>active profile</small></article>
          <article class="metric-card"><span><!--i18n:ui-4916957fa8a5b2-->运行阶段</span><strong id="metric-phase">—</strong><small>runtime state</small></article>
        </div>
        <article class="panel subscription-onboarding" id="overview-subscription-guide" hidden>
          <div><h2><!--i18n:ui-9481ddcf8e3165-->先选用一个配置</h2><p><!--i18n:ui-3fcfe6912e3ae6-->在「订阅」统一添加和选用订阅，本地 YAML 仍在「配置」管理。</p></div>
          <button class="button button-quiet" id="overview-go-subscriptions" type="button"><!--i18n:ui-7aab1c05526797-->前往订阅</button>
        </article>
      </section>

      <section class="view-stack is-hidden" id="subscriptions-view">
        <article class="panel subscriptions-panel">
          <div class="panel-heading subscription-panel-heading">
            <div>
              <div class="section-label">SUBSCRIPTIONS</div>
              <h2><!--i18n:ui-ae326aeaea3521-->订阅源与更新状态</h2>
            </div>
            <div class="toolbar">
              <button class="button button-quiet" id="subscriptions-run-safety"><!--i18n:ui-b16cf917405dd4-->安全检查</button>
              <button class="button button-quiet" id="subscriptions-refresh-all"><!--i18n:ui-c6fae70942a27c-->刷新全部</button>
              <button class="button button-primary" id="subscriptions-add" type="button" aria-haspopup="dialog" aria-controls="managed-subscription-panel" aria-expanded="false"><!--i18n:ui-812173433fa365-->＋ 添加订阅</button>
            </div>
          </div>
          <div class="subscription-workspace">
            ${subscriptionNetworkMarkup}
            <p id="subscription-import-background" class="subscription-feedback" role="status" aria-live="polite" hidden></p>
            <p id="subscriptions-feedback" class="subscription-feedback" role="status" aria-live="polite" hidden></p>
            <div class="subscription-summary-grid">
              <div><span><!--i18n:ui-4f049417ce1df8-->活动订阅</span><strong id="subscription-summary-active">—</strong></div>
              <div><span><!--i18n:ui-351631a2ad63e5-->配置规模</span><strong id="subscription-summary-nodes"><!--i18n:ui-c4cf69f358b6c4-->尚未读取</strong></div>
              <div><span><!--i18n:ui-b067526e73e5b8-->最近更新</span><strong id="subscription-summary-updated">—</strong></div>
              <div><span><!--i18n:ui-d4443b35a83276-->网络安全</span><strong id="subscription-summary-safety"><!--i18n:ui-8f31a776d53b82-->等待检查</strong></div>
            </div>
            <section class="subscription-list-card" aria-labelledby="subscription-list-title">
              <div class="subscription-card-heading">
                <div><h3 id="subscription-list-title"><!--i18n:ui-1951793fa708f4-->订阅列表</h3><p id="subscription-list-caption"><!--i18n:ui-465c03b272eafb-->读取中</p></div>
                <button class="button button-quiet" id="subscriptions-refresh-list"><!--i18n:ui-e28be7098db113-->刷新列表</button>
              </div>
              <div id="subscription-manager-list" class="subscription-manager-list empty-state"><!--i18n:ui-984b27f10d317e-->还没有远程订阅</div>
            </section>
          </div>
        </article>
      </section>

      <section class="view-stack is-hidden" id="profiles-view">
        <div class="split-grid">
          <article class="panel">
            <div class="panel-heading"><div><div class="section-label">PROFILES</div><h2 id="profile-list-title"><!--i18n:ui-1bc96e670a8e29-->配置档案</h2></div><button class="button button-quiet" id="profiles-refresh"><!--i18n:ui-e28be7098db113-->刷新列表</button></div>
            <div id="profile-list" class="profile-list empty-state"><!--i18n:ui-05c0a49d7a954e-->还没有配置档案</div>
          </article>
          <article class="panel" id="profile-detail-panel">
            <div class="panel-heading"><div><div class="section-label">DETAIL</div><h2 id="profile-detail-title"><!--i18n:ui-48969d3b3eba30-->选择一个配置</h2></div></div>
            <div id="profile-detail" class="empty-state"><!--i18n:ui-0d149c8c6f8cb9-->在左侧选择配置后查看版本和校验结果。</div>
          </article>
        </div>
        <article class="panel">
          <div class="panel-heading"><div><div class="section-label">LOCAL YAML</div><h2><!--i18n:ui-a1a0024c56b636-->本地 YAML 配置</h2></div><label class="button button-quiet file-button" for="yaml-file"><!--i18n:ui-2a36e4c42ca7d4-->打开 YAML</label></div>
          <input id="yaml-file" type="file" accept=".yaml,.yml,text/plain" hidden />
          <div class="editor-toolbar">
            <input id="inline-name" class="profile-name" value="本地配置" aria-label="配置名称"  data-i18n-aria-label="ui-9919db867bd43b"/>
            <button class="button button-quiet" id="load-sample"><!--i18n:ui-a146f0457cab9b-->载入示例</button>
            <button class="button button-quiet" id="inspect-yaml"><!--i18n:ui-2170ca3405db0e-->只检查</button>
            <span class="editor-spacer"></span>
            <span id="yaml-summary" class="hint"><!--i18n:ui-d64a0b1f2602c4-->等待配置</span>
            <button class="button button-primary" id="create-inline"><!--i18n:ui-9e1d1a2c6710b2-->创建并激活</button>
          </div>
          <textarea id="yaml-source" class="config-editor" placeholder="粘贴 Clash Meta / Mihomo YAML…" spellcheck="false" data-i18n-placeholder="ui-c135bef7fe069a"></textarea>
        </article>
      </section>

      <section class="view-stack is-hidden" id="proxies-view">
        <article class="panel proxy-groups-panel">
          <div class="panel-heading"><div><div class="section-label">AI PROXY</div><h2><!--i18n:ui-a451c12fed91d7-->AI 代理</h2></div><div class="toolbar"><button class="button button-quiet" data-i18n-text="ui-181216110de151" id="proxies-current-node">当前 AI 节点</button><button class="button button-quiet" id="proxies-refresh"><!--i18n:ui-aee88743413144-->刷新</button></div></div>
          <div id="proxy-mode-notice" class="warning-box" hidden><p><!--i18n:ui-fccb0dfb69f588-->自选节点正在生效，AI 策略已暂停。二者只能启用一个；Codex 路由接入保持独立。</p><button class="button button-quiet" id="proxy-mode-restore"><!--i18n:ui-c8611fddf448df-->使用 AI 代理</button></div>
          <fieldset id="proxy-mode-controls"><legend class="sr-only"><!--i18n:ui-892022231ef8e8-->代理策略控制</legend>
          <div id="openai-policy-card" class="openai-policy-card"></div>
          ${openAiCostsMarkup}
          </fieldset>
        </article>
      </section>

      <section class="view-stack is-hidden" id="manual-view">${manualOutboundMarkup}</section>
      <section class="view-stack is-hidden" id="routing-view">
        ${domainRoutingMarkup}
      </section>
      <section class="view-stack is-hidden" id="programs-view">
        <p><!--i18n:ui-37f39a2fffae2b-->程序代理暂时停用；已保存的条目保持不变。</p>
      </section>

      <section class="view-stack is-hidden" id="rules-view">
        ${ruleManagerMarkup}
      </section>

      <section class="view-stack is-hidden" id="connections-view">
        <article class="panel">
          <div class="panel-heading"><div><div class="section-label">CONNECTIONS</div><h2><!--i18n:ui-3726bcb6903fa0-->活动连接</h2></div><button class="button button-quiet" id="connections-refresh"><!--i18n:ui-aee88743413144-->刷新</button></div>
          <div id="connection-totals" class="summary-strip"></div>
          <div class="table-wrap"><table><thead><tr><th><!--i18n:ui-57060c88a36bf3-->目标</th><th><!--i18n:ui-97b31b5d63f57e-->网络</th><th><!--i18n:ui-1123245d1bed08-->规则</th><th><!--i18n:ui-575059b934f61b-->代理链</th><th><!--i18n:ui-81a9d0b5a2a24f-->流量</th><th></th></tr></thead><tbody id="connections-body"><tr><td colspan="6"><!--i18n:ui-e972ce15d4fbc7-->启动后加载连接</td></tr></tbody></table></div><button id="connections-more" class="button button-quiet" hidden><!--i18n:ui-331af79f34e7a5-->显示更多</button>
        </article>
      </section>

      <section class="view-stack is-hidden" id="logs-view">
        <article class="panel">
          <div class="panel-heading"><div><div class="section-label">LOGS</div><h2><!--i18n:ui-d6a9e3ed2d28c1-->应用与 Mihomo 日志</h2></div><div class="toolbar"><button class="button button-quiet" id="logs-refresh"><!--i18n:ui-aee88743413144-->刷新</button><button class="button button-danger" id="logs-clear"><!--i18n:ui-1ef3de06b32e52-->清空</button></div></div>
          <div id="log-list" class="log-list empty-state"><!--i18n:ui-10fafbeaa7fddd-->暂无日志</div>
        </article>
      </section>

      <section class="view-stack is-hidden" id="diagnostics-view">
        <article class="panel">
          <div class="panel-heading"><div><div class="section-label">DIAGNOSTICS</div><h2><!--i18n:ui-a45785d0a2a0d4-->分层诊断</h2></div><button class="button button-primary" id="run-diagnostics"><!--i18n:ui-06c9c731e4510a-->立即诊断</button></div>
          <p id="diagnostic-status" class="hint diagnostic-status" role="status" aria-live="polite" aria-atomic="true"><!--i18n:ui-2852e173c036d3-->按顺序检查核心、配置、端口与实际代理请求。</p>
          <div id="diagnostic-list" class="diagnostic-list" role="list" aria-label="诊断结果" aria-busy="false" data-i18n-aria-label="ui-7feaebd0b48c79"></div>
        </article>
      </section>

      <section class="view-stack is-hidden" id="settings-view">
        ${preferencesMarkup}
        ${proxyCompatibilityMarkup}
        <article class="panel tun-helper-panel">
          <div class="panel-heading">
            <div><div class="section-label">PRIVILEGED TUN</div><h2 id="tun-panel-heading" data-i18n-live><!--i18n:ui-9fa47c3f398b8f-->TUN 权限</h2></div>
            <span class="control-state-pill" id="tun-helper-state" data-i18n-live><!--i18n:ui-d85ff08f914184-->正在检查</span>
          </div>
          <div class="tun-helper-summary">
            <div class="tun-helper-mark">T</div>
            <div><strong id="tun-helper-title" data-i18n-live><!--i18n:ui-06711aa9e70c02-->正在检查 TUN 权限</strong><p id="tun-helper-message" data-i18n-live><!--i18n:ui-0c978fc44e72e6-->正在读取当前系统的 TUN 运行方式。</p></div>
          </div>
          <div class="about-grid tun-helper-details">
              <span id="tun-helper-protocol-label" data-i18n-live><!--i18n:ui-acbb40673c951d-->协议版本</span><strong id="tun-helper-protocol" data-i18n-live>—</strong>
            <span><!--i18n:ui-e9addb491cb874-->特权内核</span><strong id="tun-helper-runtime" data-i18n-live><!--i18n:ui-62cdc8713bcf76-->未运行</strong>
          </div>
          <div class="toolbar tun-helper-actions">
            <button class="button button-primary" id="tun-helper-install" type="button"><!--i18n:ui-688f5b5a3eb607-->安装辅助服务</button>
            <button class="button button-quiet" id="tun-helper-repair" data-i18n-live type="button"><!--i18n:ui-2364dd9ac641de-->重新关联辅助服务</button>
            <button class="button button-quiet" id="tun-helper-open-settings" type="button"><!--i18n:ui-0407dbdaf0dd84-->打开系统设置</button>
            <button class="button button-danger" id="tun-helper-uninstall" type="button"><!--i18n:ui-97f2adea4b603a-->卸载辅助服务</button>
          </div>
        </article>
        <article class="panel">
          <div class="section-label">VERSIONS</div>
          <div class="about-grid"><span><!--i18n:ui-63c73c4730f447-->应用</span><strong id="about-app">—</strong><span>Mihomo</span><strong id="about-core">—</strong><span><!--i18n:ui-910887705c7a66-->平台</span><strong id="about-platform">—</strong></div>
        </article>
      </section>
      </div>

    </main>
      ${subscriptionImportMarkup}
      <div class="toast" id="toast" role="status" aria-live="polite"></div>
      <div class="app-update-notice" id="app-update-notice" hidden>
        <button class="app-update-notice-open" id="app-update-notice-open" type="button">
          <strong id="app-update-notice-version"></strong>
          <span><!--i18n:update-card-open-->查看更新</span>
        </button>
        <button class="button button-quiet app-update-notice-dismiss" id="app-update-notice-dismiss" type="button"
          aria-label="关闭更新提醒" data-i18n-aria-label="update-card-dismiss">×</button>
      </div>
      <div class="visually-hidden" id="app-update-announcement" role="status" aria-live="polite"></div>
      <div class="confirmation-modal-backdrop is-hidden" id="confirmation-modal" role="presentation" aria-hidden="true">
        <section class="confirmation-modal" role="alertdialog" aria-modal="true" aria-labelledby="confirmation-title" aria-describedby="confirmation-message">
          <div class="confirmation-modal-copy">
            <h2 id="confirmation-title"><!--i18n:ui-f8347f9a9dccb2-->确认操作</h2>
            <p id="confirmation-message"></p>
          </div>
          <div class="confirmation-modal-actions">
            <button class="button button-quiet" type="button" data-confirmation-action="cancel"><!--i18n:ui-2cd0f3be8738a8-->取消</button>
            <button class="button button-danger" type="button" data-confirmation-action="confirm"><!--i18n:ui-36f33adaf09426-->确认</button>
          </div>
        </section>
      </div>
      <div class="node-modal-backdrop is-hidden" id="node-details-modal" role="presentation" aria-hidden="true">
        <section class="node-details-modal" role="dialog" aria-modal="true" aria-labelledby="node-details-title">
          <div id="node-details-content"></div>
        </section>
      </div>
  </div>
`;

const $ = <T extends HTMLElement>(selector: string) => document.querySelector<T>(selector);
const $$ = <T extends HTMLElement>(selector: string) => [...document.querySelectorAll<T>(selector)];
const languageInput = $<HTMLSelectElement>("#settings-language")!;
const languageStatus = $("#language-status")!;
const languageSetup = $("#language-setup")!;
const languageSetupForm = $<HTMLFormElement>("#language-setup-form")!;
const languageSetupInput = $<HTMLSelectElement>("#language-setup-select")!;
const languageSetupContinue = $<HTMLButtonElement>("#language-setup-continue")!;
const languageSetupError = $("#language-setup-error")!;
languageInput.innerHTML = localeOptions() + '<option value="system"><!--i18n:language-system-->跟随系统</option>';
const overviewExtension = mountOverview();
window.addEventListener("pagehide", observeLocalizedMarkup(app), { once: true });
let appLocale = initialLocale;

async function selectLocale(locale: AppLocale) {
  await prepareAppLocale(locale.language);
  applyAppLocale(locale);
  appLocale = locale;
  languageInput.value = locale.preference;
  languageStatus.textContent = message("language-description") ?? "选择后立即切换并自动保存。";
  if (store.settings) store.settings = { ...store.settings, locale: locale.preference };
}

languageInput.addEventListener("change", async () => {
  const preference = languageInput.value;
  const hadFocus = document.activeElement === languageInput;
  languageInput.disabled = true;
  languageInput.setAttribute("aria-busy", "true");
  try {
    if (preference !== "system") await prepareAppLocale(preference);
    await selectLocale(await api.setAppLocale(preference));
  } catch {
    languageInput.value = appLocale.preference;
    languageStatus.textContent = message("language-save-error") ?? "未能保存语言，请重试。";
  } finally {
    languageInput.disabled = false;
    languageInput.removeAttribute("aria-busy");
    if (hadFocus && document.activeElement === document.body) languageInput.focus({ preventScroll: true });
  }
});

const showMainInterface = () => {
  languageSetup.hidden = true;
  languageInput.disabled = false;
  app.hidden = false;
  renderUpdateNotice();
};

languageSetupForm.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (languageSetupContinue.disabled) return;
  const preference = languageSetupInput.value;
  languageSetupContinue.disabled = true;
  languageSetupInput.disabled = true;
  languageSetupError.hidden = true;
  try {
    if (preference !== "system") await prepareAppLocale(preference);
    await selectLocale(await api.setAppLocale(preference));
    showMainInterface();
  } catch {
    setMessage(languageSetupError, "language-save-error", "未能保存语言，请重试。");
    languageSetupError.hidden = false;
  } finally {
    languageSetupContinue.disabled = false;
    languageSetupInput.disabled = false;
  }
});

void api.appLocale().then(async (locale) => {
  await selectLocale(locale);
  if (!locale.selectionPending) {
    showMainInterface();
    return;
  }
  languageSetupInput.innerHTML = localeOptions();
  const system = new Option("", "system");
  languageSetupInput.add(system);
  setMessage(system, "language-system", "跟随系统");
  setMessage($("#language-setup-heading")!, "language-heading", "界面语言");
  setMessage(languageSetupContinue, "language-continue", "继续");
  languageSetupInput.value = locale.language;
  languageSetup.hidden = false;
  languageSetupInput.focus();
}).catch(async () => {
  await selectLocale(initialLocale);
  showMainInterface();
});
let confirmationResolver: ((confirmed: boolean) => void) | null = null;
let confirmationReturnFocus: HTMLElement | null = null;
const viewScrollPositions: Partial<Record<ViewName, number>> = {};
let scrollRestoreFrame: number | null = null;

function syncModalScrollLock() {
  const confirmationOpen =
    $("#confirmation-modal")?.classList.contains("is-hidden") === false;
  const nodeDetailsOpen =
    $("#node-details-modal")?.classList.contains("is-hidden") === false;
  const subscriptionOpen = $("#managed-subscription-panel")?.hasAttribute("open") === true;
  document.documentElement.classList.toggle(
    "is-modal-open",
    confirmationOpen || nodeDetailsOpen || subscriptionOpen,
  );
}

function restoreViewScroll(view: ViewName) {
  continuousScrolling.cancel();
  const scroller = $("#page-scroll");
  if (!scroller) return;
  if (scrollRestoreFrame !== null) window.cancelAnimationFrame(scrollRestoreFrame);
  scrollRestoreFrame = window.requestAnimationFrame(() => {
    scrollRestoreFrame = null;
    if (store.view !== view) return;
    scroller.scrollTo({ top: viewScrollPositions[view] ?? 0, behavior: "instant" });
  });
}

function escapeHtml(value: unknown): string {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#039;");
}

function toast(
  message: string,
  kind: "info" | "success" | "error" = "info",
  placement: "bottom-right" | "top-right" = "bottom-right",
) {
  const element = $("#toast");
  if (!element) return;
  setLocalizedText(element, message);
  element.dataset.kind = kind;
  element.dataset.placement = placement;
  element.classList.add("is-visible");
  window.setTimeout(() => element.classList.remove("is-visible"), 4200);
}

function closeConfirmation(confirmed: boolean) {
  const modal = $("#confirmation-modal");
  modal?.classList.add("is-hidden");
  modal?.setAttribute("aria-hidden", "true");
  syncModalScrollLock();
  const resolve = confirmationResolver;
  const returnFocus = confirmationReturnFocus;
  confirmationResolver = null;
  confirmationReturnFocus = null;
  resolve?.(confirmed);
  window.requestAnimationFrame(() => {
    if (!confirmationResolver && returnFocus?.isConnected) returnFocus.focus();
  });
}

function confirmAction(options: {
  title: string;
  message: string;
  confirmLabel?: string;
  returnFocus?: HTMLElement | null;
}): Promise<boolean> {
  if (confirmationResolver) closeConfirmation(false);
  const modal = $("#confirmation-modal");
  const title = $("#confirmation-title");
  const message = $("#confirmation-message");
  const confirmButton = $(
    "#confirmation-modal [data-confirmation-action='confirm']",
  ) as HTMLButtonElement | null;
  if (!modal || !title || !message || !confirmButton) return Promise.resolve(false);

  title.textContent = options.title;
  message.textContent = options.message;
  setLocalizedText(confirmButton, options.confirmLabel ?? "确认");
  const destructive = /删除|清空|恢复|停止|关闭|卸载/.test(options.title);
  confirmButton.classList.toggle("button-danger", destructive);
  confirmButton.classList.toggle("button-primary", !destructive);
  confirmationReturnFocus = options.returnFocus ?? (document.activeElement instanceof HTMLElement ? document.activeElement : null);
  modal.classList.remove("is-hidden");
  modal.setAttribute("aria-hidden", "false");
  syncModalScrollLock();

  return new Promise((resolve) => {
    confirmationResolver = resolve;
    window.requestAnimationFrame(() => {
      if (confirmationResolver === resolve) $("#confirmation-modal [data-confirmation-action='cancel']")?.focus();
    });
  });
}

async function action<T>(label: string, operation: () => Promise<T>): Promise<T | null> {
  try {
    const result = await operation();
    if (label) toast(label, "success");
    return result;
  } catch (error) {
    toast(errorMessage(error), "error");
    return null;
  }
}

function formatBytes(value: unknown): string {
  const number = Number(value ?? 0);
  if (!Number.isFinite(number) || number <= 0) return "0 B";
  const units = ["B", "KiB", "MiB", "GiB"];
  const index = Math.min(Math.floor(Math.log(number) / Math.log(1024)), units.length - 1);
  return `${(number / 1024 ** index).toFixed(index ? 1 : 0)} ${units[index]}`;
}

function formatTrafficRate(bytesPerSecond: number | null | undefined): string {
  const value = Math.max(0, Number(bytesPerSecond ?? 0));
  const units = ["B/s", "KB/s", "MB/s", "GB/s"];
  let scaled = value;
  let index = 0;
  while (scaled >= 1024 && index < units.length - 1) {
    scaled /= 1024;
    index += 1;
  }
  const digits = index === 0 || scaled >= 100 ? 0 : 1;
  return `${scaled.toFixed(digits)} ${units[index]}`;
}

function renderGlobalTraffic() {
  const container = $("#global-traffic-compact");
  if (!container) return;
  const enabled = store.settings?.showGlobalTraffic ?? store.globalTraffic?.enabled ?? true;
  container.classList.toggle("is-hidden", !enabled);
  overviewExtension?.traffic(store.globalTraffic, enabled);
  if (!enabled) return;
  const upload = store.globalTraffic ? formatTrafficRate(store.globalTraffic.uploadBytesPerSecond) : "—";
  const download = store.globalTraffic ? formatTrafficRate(store.globalTraffic.downloadBytesPerSecond) : "—";
  $("#global-upload-rate")!.textContent = upload;
  $("#global-download-rate")!.textContent = download;
  const interfaces = store.globalTraffic?.interfaces ?? [];
  container.title = interfaces.length
    ? `系统全局流量 · ${interfaces.join(", ")}`
    : "系统全局流量";
}

function formatDate(value: string | null | undefined): string {
  return value ? new Date(value).toLocaleString(formatLocale()) : "—";
}

function formatPolicyDate(value: string | null | undefined): string {
  if (!value) return "—";
  const date = new Date(value);
  const now = new Date();
  const sameDay =
    date.getFullYear() === now.getFullYear() &&
    date.getMonth() === now.getMonth() &&
    date.getDate() === now.getDate();
  return sameDay
    ? `今天 ${date.toLocaleTimeString(formatLocale(), { hour: "2-digit", minute: "2-digit" })}`
    : date.toLocaleString(formatLocale(), {
        month: "numeric",
        day: "numeric",
        hour: "2-digit",
        minute: "2-digit",
      });
}

function modeLabel(mode: NetworkMode | undefined): string {
  return mode === "system_proxy" ? "系统代理" : mode === "tun" ? "TUN" : "本地端口";
}

function phaseLabel(phase: string | undefined): string {
  const labels: Record<string, string> = {
    uninitialized: "未初始化",
    stopped: "已停止",
    validating: "校验中",
    starting: "启动中",
    running: "运行中",
    stopping: "停止中",
    crashed: "异常退出",
    recovering: "恢复中",
  };
  return labels[phase ?? "stopped"] ?? phase ?? "已停止";
}

const connectionFeedback = mountConnectionFeedback(document.querySelector<HTMLElement>("#connection-feedback")!, async name => {
  if (["settings", "profiles", "subscriptions", "diagnostics"].includes(name)) { navigate(name as ViewName); return; }
  if (name === "refresh") { await refreshRuntimeOnly(); await refreshConnectionFeedback(); return; }
  if (name === "retry") {
    const mode = connectionFeedback.snapshot()?.mode ?? store.settings?.networkMode ?? "manual";
    if (store.runtime?.phase === "running") { await switchNetworkMode(mode); return; }
    await startRuntime(mode === "manual" ? "previous" : mode); return;
  }
  connectionFeedback.accept(await api.recheckConnection());
});
window.addEventListener("pagehide", () => connectionFeedback.dispose(), { once: true });
async function refreshConnectionFeedback() {
  try { connectionFeedback.accept(await api.connectionFeedback()); }
  catch { /* A transient status-read failure never changes a known runtime state. */ }
}

function refreshBase(): Promise<boolean> {
  const context = dataContext();
  return pageReads.run('base', context, async () => {
    if (context !== dataContext()) return false;
    baseLoading = true; renderHeader();
    try {
      const refreshed = await performBaseRead();
      if (refreshed) maybeAutoDownload();
      return refreshed;
    }
    finally { baseLoading = false; renderHeader(); }
  });
}
async function performBaseRead() {
  const requestedBaseRead = ++baseReadSequence;
  const selectedProfileId = store.selectedProfile?.profile.id;
  const requestedThemeRevision = themeController.mutationRevision;
  const requestedRuntimeRevision = runtimeMutationRevision;
  const requestedDuringRuntimeWrite = runtimeActionInFlight || networkModeSwitching || settingsSaving || manualModeSwitching;
  const result = await action("", async () => {
    const [
      appInfo,
      settings,
      binary,
      runtime,
      systemProxy,
      tunHelper,
      profiles,
      subscriptions,
      activeProfile,
      openAiTask,
      globalTraffic,
      manualOutbound,
      selectedDetails,
    ] =
      await Promise.all([
        api.appInfo(),
        api.settings(),
        api.binary(),
        api.runtime(),
        api.systemProxy(),
        Promise.resolve(store.tunHelper),
        api.profiles(),
        api.subscriptions(),
        api.activeProfile(),
        api.openAiPolicyTask(),
        api.globalTraffic(),
        api.manualOutbound().catch(() => store.manualOutbound),
        selectedProfileId ? api.profileDetails(selectedProfileId).catch(() => null) : Promise.resolve(null),
      ]);
    // A read started before/during a runtime or settings write must not put
    // the old network mode and runtime status back into the toolbar.
    if (requestedBaseRead !== baseReadSequence || requestedDuringRuntimeWrite || requestedRuntimeRevision !== runtimeMutationRevision || runtimeActionInFlight || networkModeSwitching || settingsSaving || manualModeSwitching) return;
    if (!themeController.sync(settings.theme, requestedThemeRevision)) {
      settings.theme = themeController.snapshot.preference;
    }
    if (activeProfile?.profile.id !== store.activeProfile?.profile.id || activeProfile?.profile.activeRevisionId !== store.activeProfile?.profile.activeRevisionId || runtime?.phase !== "running") {
      proxyReadSequence++;
      store.proxies = null;
      store.rules = null; store.connections = null;
      overviewNodeDetails = {};
    }
    for (const subscription of subscriptions) {
      subscription.status = newestSubscriptionStatus(store.subscriptions.find(s => s.profile.id === subscription.profile.id)?.status, subscription.status);
    }
    Object.assign(store, {
      appInfo,
      settings,
      binary,
      runtime,
      systemProxy,
      tunHelper,
      profiles: synchronizedProfiles(profiles ?? [], subscriptions),
      subscriptions,
      activeProfile,
      openAiTask,
      globalTraffic,
      manualOutbound,
    });
    proxyReadIssue = '';
    if (store.selectedProfile?.profile.id === selectedProfileId) {
      const current = store.profiles.find(profile => profile.id === selectedProfileId);
      store.selectedProfile = current && selectedDetails && selectedDetails.profile.id === current.id && selectedDetails.profile.activeRevisionId === current.activeRevisionId ? { ...selectedDetails, profile: current } : null;
    }
    return true;
  });
  if (result !== true) return false;
  invalidateNodeDetailsContext();
  renderHeader();
  renderOverview();
  renderProfiles();
  renderSubscriptions();
  renderManualMode();
  renderSettings();
  renderOpenAiPolicy();
  renderGlobalTraffic();
  void openAiCosts.refresh();
  const initialRouteRead = localRouting.refresh(true);
  void refreshProxyControls();
  // Helper readiness is independent of menu/profile rendering. A slow service
  // handshake must not hold the entire base snapshot behind Promise.all.
  refreshHelperStatus(initialRouteRead);
  void refreshSessionResume();
  void refreshProxies(true);
  return true;
}

// Base and runtime reads may overlap even within the same mutation revision.
// Order *issued* helper reads, not whichever IPC reply happens to arrive last.
let helperReadSequence = 0;
function refreshHelperStatus(initialRead?: Promise<void>) {
  const request = ++helperReadSequence;
  const revision = runtimeMutationRevision;
  void api.tunHelperStatus().then(helper => {
    if (revision === runtimeMutationRevision && request === helperReadSequence) {
      observeHelperStatus(helper, initialRead);
    }
  }).catch(() => {});
}

// The helper arrives independently after the base snapshot. That late answer
// changes the route verification key. Reconcile only that transition; do not
// block startup, change ingress or poll on every helper response.
function observeHelperStatus(helper: TunHelperStatus, initialRead?: Promise<void>) {
  if (!helper) return;
  const changed = store.tunHelper?.state !== helper.state || store.tunHelper.runtimeRunning !== helper.runtimeRunning;
  store.tunHelper = helper;
  renderTunHelper();
  if (!overviewExtension || !changed) return;
  const revision = runtimeMutationRevision;
  // Wait for the prior read to leave its finally block: a join after its last
  // await may return the old promise without performing the trailing read.
  void Promise.resolve(initialRead).then(() => {
    if (revision !== runtimeMutationRevision || store.tunHelper?.state !== helper.state ||
        store.tunHelper.runtimeRunning !== helper.runtimeRunning) return;
    return localRouting.refresh(true);
  }).catch(() => {});
}

function renderSessionResume() {
  const presentation = sessionResumePresentation(sessionResumeStatus);
  $("#session-resume-notice")!.classList.toggle("is-hidden", !presentation.visible);
  setLocalizedText($("#session-resume-title")!, presentation.title);
  setLocalizedText($("#session-resume-message")!, presentation.message);
  setLocalizedText($("#session-resume-status")!, sessionResumeStatus?.message);
  if (store.settings) {
    const mode = startupModeDraft ?? startupModeFromSettings(store.settings);
    setLocalizedText($("#session-resume-help")!, (startupModeDraft ? "待保存：" : "") + startupModeHelp(store.settings, mode));
  }
  const registration = startupRegistrationPresentation(startupStatus);
  setLocalizedText($("#startup-registration-status")!, registration.text);
  $("#startup-registration-status")!.classList.toggle("startup-registration-issue", registration.issue);
  const repair = $("#settings-startup-repair") as HTMLButtonElement;
  repair.classList.toggle("is-hidden", startupStatus?.repairAvailable !== true);
  repair.disabled = startupRepairBusy || settingsSaving || startupModeDraft !== null;
  setLocalizedText(repair, startupRepairBusy ? "正在关联…" : "修复登录启动");
  $("#settings-startup-open")!.classList.toggle("is-hidden", store.appInfo?.targetOs !== "macos" || startupStatus?.state !== "requires_approval");
}

async function refreshSessionResume(force = false) {
  if (sessionResumeReadBusy) {
    if (force) sessionResumeReadAgain = true;
    return;
  }
  sessionResumeReadBusy = true;
  const revision = sessionResumeRevision;
  try {
    const status = await api.sessionResume();
    void refreshConnectionFeedback();
    const registration = store.view === "settings" || startupStatus === null || force
      ? await api.startupStatus().catch(() => null)
      : undefined;
    if (revision !== sessionResumeRevision) return;
    if (registration !== undefined) startupStatus = registration;
    const wasBusy = sessionResumePresentation(sessionResumeStatus).busy;
    sessionResumeStatus = status;
    renderSessionResume();
    renderHeader();
    if (wasBusy && !sessionResumePresentation(status).busy) void refreshBase();
  } catch {
    // Status reads never start a core or guess whether restoration succeeded.
    if (revision === sessionResumeRevision) setLocalizedText($("#session-resume-status")!, "恢复状态暂时无法读取，可点击刷新重试。");
  } finally {
    sessionResumeReadBusy = false;
    if (sessionResumeReadAgain) {
      sessionResumeReadAgain = false;
      void refreshSessionResume();
    }
  }
}

function currentProxyPresentation() {
  return proxyPresentation({
    runtime: store.runtime, mode: store.settings?.networkMode, systemProxy: store.systemProxy,
    ingress: verifiedIngress, readIssue: proxyReadIssue, stopIssue: proxyStopIssue,
    verifiedControl: proxyControlSnapshot && proxyControlSnapshot.serial > staleNetworkProjectionSerial ? proxyControlSnapshot.network : undefined,
    activity: proxyControlSnapshot?.busy ?? (networkModeSwitching ? 'switching' : runtimeActionInFlight ? runtimeActivity ?? 'working'
      : sessionResumePresentation(sessionResumeStatus).busy ? 'restoring' : null),
  });
}

function acceptProxyControl(snapshot: ProxyControlSnapshot) {
  const previous = proxyControlSnapshot;
  if (previous && snapshot.serial <= previous.serial) return;
  proxyControlSnapshot = snapshot;
  if (snapshot.network.state === "closed" && !snapshot.busy) proxyStopIssue = '';
  const ownOperation = runtimeActionInFlight || networkModeSwitching || domainRouteChanging || settingsSaving || manualModeSwitching;
  const externalCompletion = !ownOperation && snapshot.completed > (previous?.completed ?? 0);
  if (!ownOperation && (externalCompletion || (snapshot.busy && !previous?.busy && snapshot.busy !== 'refreshing'))) {
    proxyStopIssue = '';
    runtimeMutationRevision++;
    localRouting.invalidate();
  }
  renderHeader(); renderOverview();
  if (externalCompletion) {
    // A panel action can change the runtime while the main window is hidden.
    // Refresh its dependent views without bringing it forward or resetting drafts.
    void refreshBase();
    void refreshSessionResume(true);
  }
}

async function refreshProxyControls() {
  try { acceptProxyControl(await api.proxyControlStatus()); }
  catch { /* The backend lifecycle gate can close while the window is hidden. */ }
}

function renderHeader() {
  const running = store.runtime?.phase === "running";
  const mode = store.settings?.networkMode;
  const controlsBusy = proxyControlsPending() || networkModeSwitching || runtimeActionInFlight || settingsSaving || manualModeSwitching || domainRouteChanging;
  const restoring = sessionResumePresentation(sessionResumeStatus).busy;
  localRouting.render();
  const presentation = currentProxyPresentation();
  ($("#global-refresh") as HTMLButtonElement).disabled = controlsBusy || baseLoading;
  setLocalizedText($("#global-refresh")!, baseLoading ? "正在刷新…" : "刷新");
  const systemProxyActive = presentation.systemProxyActive;
  const tunActive = presentation.tunActive;
  $("#platform-chip")!.textContent = store.appInfo
    ? `${store.appInfo.targetOs} · ${store.appInfo.targetArch}`
    : "—";
  setLocalizedText($("#application-runtime-state")!, presentation.label);
  $("#application-runtime-state")!.title = presentation.message;
  setPlainText($("#application-profile-state")!, store.activeProfile?.profile.displayName, "未选择订阅");
  setLocalizedText($("#application-mode-state")!, modeLabel(mode));
  $("#application-status-dot")!.classList.toggle("is-running", presentation.active);
  $("#application-status-dot")!.classList.toggle("is-busy", controlsBusy);
  $("#sidebar-version")!.textContent = store.appInfo ? `v${store.appInfo.version}` : "";
  setLocalizedText($("#page-title")!, NAV_ITEMS.find((item) => item.id === store.view)!.label);
  document.documentElement.dataset.runtimeRunning = String(running);
  setLocalizedText($("#sidebar-status")!, presentation.label);
  $("#sidebar-status")!.title = presentation.message;
  $("#sidebar-status-dot")!.classList.toggle("is-running", presentation.active);
  renderGlobalTraffic();
  const systemProxyButton = $("#global-system-proxy") as HTMLButtonElement;
  const tunButton = $("#global-tun") as HTMLButtonElement;
  systemProxyButton.classList.toggle("is-active", systemProxyActive);
  systemProxyButton.setAttribute("aria-pressed", String(systemProxyActive));
  systemProxyButton.disabled = controlsBusy || restoring || !(proxyControlSnapshot?.canSwitch ?? Boolean(store.settings && store.activeProfile));
  tunButton.classList.toggle("is-active", tunActive);
  tunButton.setAttribute("aria-pressed", String(tunActive));
  tunButton.title = proxyControlSnapshot?.tunHint || (store.tunHelper?.message ?? "TUN 使用最小权限 Helper 接管系统流量");
  tunButton.disabled = controlsBusy || restoring || !(proxyControlSnapshot?.canSwitch ?? Boolean(store.settings && store.activeProfile)) || store.appInfo?.targetOs === "linux" || (proxyControlSnapshot?.tunSupported ?? store.tunHelper?.supported) === false;
  ($("#global-start") as HTMLButtonElement).disabled = !(proxyControlSnapshot?.canStart ?? (canStartRuntime(store.runtime) && Boolean(store.settings && store.activeProfile) && !proxyReadIssue)) || controlsBusy || restoring;
  ($("#global-stop") as HTMLButtonElement).disabled = !(proxyControlSnapshot?.canStop ?? Boolean(canStopSession(store.runtime?.phase, sessionResumeStatus, startupStatus) || store.systemProxy?.active || proxyStopIssue)) || controlsBusy;
  overviewExtension?.header(presentation, store.runtime, controlsBusy || restoring);
  $("#about-app")!.textContent = store.appInfo?.version ?? "—";
  setLocalizedText($("#about-core")!, store.binary?.version ?? "未找到");
  $("#about-platform")!.textContent = store.appInfo
    ? `${store.appInfo.targetOs} ${store.appInfo.targetArch}`
    : "—";
}

function renderOverview() {
  if (!['overview'].includes(store.view)) return;
  $("#overview-subscription-guide")!.hidden = !store.appInfo || Boolean(store.activeProfile);
  const runtime = store.runtime;
  const presentation = currentProxyPresentation();
  setLocalizedText($("#connection-state")!, presentation.label);
  setLocalizedText($("#connection-message")!, presentation.message || runtime?.message || "等待运行时状态");
  $("#connection-dot")!.classList.toggle("is-running", presentation.active);
  setLocalizedText($("#runtime-version")!, runtime?.version ?? store.binary?.version ?? "未找到");
  $("#runtime-pid")!.textContent = runtime?.pid ? String(runtime.pid) : "—";
  $("#runtime-config")!.textContent = runtime?.configPath ?? "—";
  setLocalizedText($("#overview-mode")!, modeLabel(store.settings?.networkMode));
  $("#overview-endpoint")!.textContent = store.settings
    ? `127.0.0.1:${store.settings.mixedPort}`
    : "—";
  setLocalizedText($("#overview-system-proxy")!, store.systemProxy?.active ? "已接管" : "未接管");
  setPlainText($("#overview-profile")!, store.activeProfile?.profile.displayName, "未选择");
  setLocalizedText($("#control-profile-caption")!, store.activeProfile
    ? `当前订阅：${store.activeProfile.profile.displayName}`
    : "当前订阅：未选择");
  setLocalizedText($("#control-runtime-pill")!, presentation.label);
  $("#control-runtime-pill")!.classList.toggle("is-running", presentation.active);
  const systemProxySwitch = $("#home-system-proxy") as HTMLInputElement;
  const tunSwitch = $("#home-tun") as HTMLInputElement;
  const restoring = sessionResumePresentation(sessionResumeStatus).busy;
  systemProxySwitch.checked = presentation.systemProxyActive;
  tunSwitch.checked = presentation.tunActive;
  const controlsBusy = proxyControlsPending() || networkModeSwitching || runtimeActionInFlight || settingsSaving || manualModeSwitching || domainRouteChanging;
  systemProxySwitch.disabled = controlsBusy || restoring || !(proxyControlSnapshot?.canSwitch ?? Boolean(store.settings && store.activeProfile));
  tunSwitch.disabled = systemProxySwitch.disabled || store.appInfo?.targetOs === "linux" || (proxyControlSnapshot?.tunSupported ?? store.tunHelper?.supported) === false;
  tunSwitch.title = store.tunHelper?.message ?? "正在读取此平台的 TUN 支持情况";
  const routingMode = store.activeProfile?.profile.routingMode ?? "rule";
  $$("#home-routing-mode button").forEach((button) => {
    button.classList.toggle("is-active", button.dataset.routingMode === routingMode);
    (button as HTMLButtonElement).disabled = !store.activeProfile || store.manualOutbound?.mode !== "manual" || Boolean(store.manualOutbound?.legacySelection);
  });
  setLocalizedText($("#control-hint")!, store.activeProfile
    ? `${store.activeProfile.profile.displayName} · ${modeLabel(store.settings?.networkMode)} · ${routingMode === "global" ? "全局" : routingMode === "direct" ? "直连" : "规则"}`
    : "先创建并激活一个订阅，再使用网络控制中心。");
  $("#metric-profiles")!.textContent = String(store.profiles.length);
  $("#metric-nodes")!.textContent = store.activeProfile?.summary
    ? String(store.activeProfile.summary.nodeCount + store.activeProfile.summary.proxyProviderCount)
    : "—";
  $("#metric-rules")!.textContent = store.activeProfile?.summary
    ? String(store.activeProfile.summary.ruleCount + store.activeProfile.summary.ruleProviderCount)
    : "—";
  setLocalizedText($("#metric-phase")!, phaseLabel(runtime?.phase));
  renderOverviewNodes();
}

function profileSourceLabel(profile: ProfileRecord): string {
  if (profile.source.type === "remote_subscription") {
    return profile.source.host;
  }
  return profile.source.type === "local_file" ? "本地文件" : "内联配置";
}

const subscriptionWindow = document.documentElement.dataset.edition === "atlas"
  ? mountSubscriptionWindow($("#subscription-manager-list")!, renderSubscriptions)
  : null;

const profileWindow = document.documentElement.dataset.edition === "atlas"
  ? mountProfileWindow($("#profile-list")!, renderProfiles)
  : null;

function renderSubscriptions() {
  if (!['subscriptions'].includes(store.view)) return;
  const list = $("#subscription-manager-list");
  if (!list) return;
  const subscriptions = store.subscriptions;
  if ($("#managed-subscription-panel")?.hasAttribute("open")) renderSubscriptionActivationHint();
  const active = subscriptions.find(({ profile }) => profile.id === store.activeProfile?.profile.id);
  let totalNodes = 0, providerCount = 0, maintained = 0;
  let latest: string | undefined;
  for (const subscription of subscriptions) {
    totalNodes += subscription.summary?.nodeCount ?? 0;
    providerCount += subscription.summary?.proxyProviderCount ?? 0;
    if (subscription.profile.openaiPolicy.autoMaintain) maintained++;
    const time = subscription.latestFetchedAt;
    if (time && (!latest || time > latest)) latest = time;
  }
  setPlainText($("#subscription-summary-active")!, active?.profile.displayName, "未选择");
  setLocalizedText($("#subscription-summary-nodes")!, `${totalNodes} 节点 · ${providerCount} 提供器`);
  $("#subscription-summary-updated")!.textContent = formatPolicyDate(latest);
  setLocalizedText($("#subscription-summary-safety")!, store.networkSafety
    ? store.networkSafety.success
      ? store.networkSafety.warnings?.length ? "联网正常 · 部分检测未通过" : "代理预检通过"
      : "代理预检失败"
    : store.runtime?.phase === "running"
      ? "等待检查"
      : "内核未运行");
  setLocalizedText($("#subscription-list-caption")!, `${subscriptions.length} 个订阅 · ${maintained} 个自动维护`);

  const visible = subscriptionWindow?.slice(subscriptions, active?.profile.id) ?? subscriptions;
  if (!visible.length) {
    list.className = "subscription-manager-list empty-state";
    setLocalizedText(list, subscriptions.length ? message("ui-12129b289261ad") : "还没有远程订阅，可在顶部添加。");
    return;
  }
  // An old localized empty-state binding must never replace a newly populated table.
  if (list.classList.contains("empty-state")) {
    setPlainText(list, "", "");
    list.className = "subscription-manager-list";
  }
  const expanded = new Set(Array.from(list.querySelectorAll<HTMLElement>('.sub-more[aria-expanded="true"]'), b => b.dataset.profileId));
  const focused = document.activeElement instanceof HTMLButtonElement && list.contains(document.activeElement)
    && document.activeElement.dataset.subscriptionAction === "activate" ? document.activeElement : null;
  const now = Date.now();
  const recommendationRanks = subscriptionRecommendationRanks(subscriptions, now);
  stableMarkup(list, subscriptionTableMarkup(visible.map((subscription) => subscriptionRowMarkup(
    { ...subscription, active: subscription.profile.id === store.activeProfile?.profile.id },
    store.openAiTask, now, subscriptionRefreshing.has(subscription.profile.id), recommendationRanks.get(subscription.profile.id),
    expanded.has(subscription.profile.id), subscriptionActivating, Boolean(subscriptionWindow),
  )).join("")));
  // Native disabled is meaningful for the active row, but must not strand keyboard focus on the document.
  if (focused?.isConnected && focused.disabled && (document.activeElement === document.body || document.activeElement === focused))
    focused.closest<HTMLElement>("[data-subscription-id]")?.focus({ preventScroll: true });
}

function renderSubscriptionActivationHint() {
  const checkbox = $<HTMLInputElement>("#managed-subscription-activate")!;
  // The empty-profile default is not authorization to replace a configuration
  // that became active while this draft was hidden or a refresh was in flight.
  if (!subscriptionImporting && !subscriptionActivationExplicit && checkbox.checked && store.activeProfile) {
    checkbox.checked = false;
    subscriptionActivationReconciled = true;
  }
  setLocalizedText($("#managed-subscription-activate-hint")!, !checkbox.checked
    ? subscriptionActivationReconciled
      ? "已有当前配置，未自动选用新订阅；如需替换，请勾选「添加后选用」。"
      : "仅保存，不替换当前配置；需要时再点击卡片上的「选用」。"
    : store.runtime?.phase === "running"
      ? "校验成功后切换运行中的配置，可能影响现有连接；不会改变系统代理或 TUN 模式。"
      : "校验成功后设为当前配置，不会自动启动核心或开启系统代理。");
}

function renderSubscriptionImportVisibility() {
  const open = $<HTMLDialogElement>("#managed-subscription-panel")!.open;
  const add = $("#subscriptions-add")!;
  const background = $("#subscription-import-background")!;
  const showProgress = subscriptionImporting && !open;
  add.setAttribute("aria-expanded", String(open));
  const label = showProgress ? "正在添加 · 查看进度" : "＋ 添加订阅";
  setLocalizedText(add, label);
  background.hidden = !showProgress;
  const status = showProgress ? $("#managed-subscription-import-status")!.textContent || "正在添加订阅…" : "";
  if (background.textContent !== status) background.textContent = status;
}

function openSubscriptionForm() {
  const dialog = $<HTMLDialogElement>("#managed-subscription-panel")!;
  if (store.view !== "subscriptions" || dialog.open) return;
  if (!subscriptionDraftInitialized) {
    subscriptionDraftInitialized = true;
    subscriptionActivationExplicit = false;
    subscriptionActivationReconciled = false;
    $<HTMLInputElement>("#managed-subscription-activate")!.checked = Boolean(store.appInfo) && !store.activeProfile;
  }
  if (!subscriptionImporting) {
    const path = $<HTMLSelectElement>("#subscription-download-path")!;
    setLocalizedText($("#managed-subscription-download-summary")!, `下载路径：${path.selectedOptions[0]?.textContent ?? "跟随 Serylane"}。如需更改，请先收起窗口。`);
  }
  renderSubscriptionActivationHint();
  subscriptionDialogRevision++;
  dialog.showModal();
  syncModalScrollLock();
  renderSubscriptionImportVisibility();
  $(subscriptionImporting ? "#managed-subscription-cancel" : "#managed-subscription-url")!.focus({ preventScroll: true });
}

function closeSubscriptionForm(returnFocus = true) {
  const dialog = $<HTMLDialogElement>("#managed-subscription-panel")!;
  if (!dialog.open) return;
  subscriptionDialogRevision++;
  dialog.close();
  syncModalScrollLock();
  renderSubscriptionImportVisibility();
  if (returnFocus && store.view === "subscriptions") $("#subscriptions-add")!.focus({ preventScroll: true });
}

function orderedProfiles() {
  const remote: ProfileRecord[] = [], local: ProfileRecord[] = [];
  for (const profile of store.profiles) {
    (profile.source.type === "remote_subscription" ? remote : local).push(profile);
  }
  return [...remote, ...local];
}

function renderProfiles() {
  if (store.view !== "profiles") return;
  const list = $("#profile-list");
  if (!list) return;
  const profiles = orderedProfiles();
  const visible = profileWindow?.slice(profiles, store.activeProfile?.profile.id) ?? profiles;
  if (!visible.length) {
    list.className = "profile-list empty-state";
    setLocalizedText(list, profiles.length ? message("ui-12129b289261ad") : "还没有配置档案");
  } else {
    if (list.classList.contains("empty-state")) {
      setPlainText(list, "", "");
      list.className = "profile-list";
    }
    const rows = (items: ProfileRecord[]) => items.map(profile => {
      const active = store.activeProfile?.profile.id === profile.id;
      const selected = (store.selectedProfile ?? store.activeProfile)?.profile.id === profile.id;
      const id = escapeHtml(profile.id);
      return `
        <button class="profile-row ${active ? "is-active" : ""} ${selected ? "is-selected" : ""}" data-profile-id="${id}" data-render-key="${id}" aria-pressed="${selected}" aria-current="${active}">
          <span class="profile-status"></span>
          <span><strong>${escapeHtml(profile.displayName)}</strong><small>${escapeHtml(profileSourceLabel(profile))}</small></span>
          <time>${escapeHtml(formatDate(profile.updatedAt))}</time>
        </button>
      `;
    }).join("");
    const remote = visible.filter(p => p.source.type === "remote_subscription");
    const local = visible.filter(p => p.source.type !== "remote_subscription");
    // Omit an off-page section, never label it empty just because it is not mounted.
    const all = profiles.length === visible.length;
    const remoteSection = !all && !remote.length ? "" : `<h3 class="profile-source-heading"><!--i18n:ui-9e46e009e1192f-->订阅配置 · 与订阅同步</h3>${rows(remote) || '<p class="hint"><!--i18n:ui-3c38970312cc1c-->尚未添加订阅</p>'}`;
    const localSection = !all && !local.length ? "" : `<h3 class="profile-source-heading"><!--i18n:ui-66be2e543e89b9-->本地 YAML</h3>${rows(local) || '<p class="hint"><!--i18n:ui-95337169b21762-->尚无本地配置</p>'}`;
    if (profileWindow) stableMarkup(list, remoteSection + localSection);
    else list.innerHTML = remoteSection + localSection;
  }
  renderProfileDetails();
}

function revealProfile(id: string) {
  if (store.view !== "profiles" || !profileWindow) return;
  profileWindow.revealAndFocus(orderedProfiles().findIndex(profile => profile.id === id));
}

let profileRequest = 0;
async function openProfile(row: HTMLElement, id: string, fromSubscription = false) {
  if (row.getAttribute("aria-busy") === "true") return;
  const ticket = ++profileRequest, context = pageContext();
  const relevant = () => ticket === profileRequest && context === pageContext() && row.isConnected;
  row.setAttribute("aria-busy", "true");
  try {
    const details = await api.profileDetails(id);
    if (!relevant()) return;
    const current = store.profiles.find(p => p.id === id);
    if (details.profile.id !== id || !current || details.profile.activeRevisionId !== current.activeRevisionId) {
      toast("活动配置已变化，请重新读取。", "info");
      return;
    }
    store.selectedProfile = { ...details, profile: current };
    if (fromSubscription) {
      navigate("profiles");
      revealProfile(id);
    } else {
      renderProfiles();
    }
  } catch (error) {
    if (relevant()) toast(errorMessage(error), "error");
  } finally {
    row.removeAttribute("aria-busy");
  }
}

function renderProfileDetails() {
  const details = store.selectedProfile ?? store.activeProfile;
  const title = $("#profile-detail-title");
  const container = $("#profile-detail");
  if (!title || !container) return;
  if (!details) {
    setLocalizedText(title, "选择一个配置");
    container.className = "empty-state";
    setLocalizedText(container, "在左侧选择配置后查看版本和校验结果。");
    return;
  }
  const { profile, summary, revisions } = details;
  setPlainText(title, profile.displayName, "选择一个配置");
  if (container.classList.contains("empty-state")) setPlainText(container, "", "");
  container.className = "profile-detail";
  container.innerHTML = `
    <div class="detail-grid">
      <span><!--i18n:ui-a488e93d69cc12-->来源</span><strong>${escapeHtml(profileSourceLabel(profile))}</strong>
      <span><!--i18n:ui-90fa45059700d6-->路由模式</span><strong>${profile.routingMode === "global" ? "全局" : profile.routingMode === "direct" ? "直连" : "规则"}</strong>
      <span><!--i18n:ui-2410d860f093b7-->节点</span><strong>${summary ? summary.nodeCount + summary.proxyProviderCount : "—"}</strong>
      <span><!--i18n:ui-d2fb017efc9792-->代理组</span><strong>${summary?.proxyGroupCount ?? "—"}</strong>
      <span><!--i18n:ui-1123245d1bed08-->规则</span><strong>${summary ? summary.ruleCount + summary.ruleProviderCount : "—"}</strong>
      <span><!--i18n:ui-bb6d237a2eee31-->OpenAI 灾备</span><strong>${profile.openaiPolicy.enabled ? `${profile.openaiPolicy.selectedNodes.length} 个节点 · 自动维护${profile.openaiPolicy.autoMaintain ? "开启" : "关闭"}` : "未启用"}</strong>
    </div>
    <div class="profile-actions">
      <button class="button button-primary" data-profile-action="activate" data-profile-id="${profile.id}"><!--i18n:ui-dd1286c29e9b15-->激活</button>
      <button class="button button-quiet" data-profile-action="refresh" data-profile-id="${profile.id}" ${profile.source.type !== "remote_subscription" ? "disabled" : ""}><!--i18n:ui-3055a035f0eb7a-->更新</button>
      <button class="button button-quiet" data-profile-action="rollback" data-profile-id="${profile.id}" ${!profile.lastKnownGoodRevisionId ? "disabled" : ""}><!--i18n:ui-6518e21a8e5ff2-->回滚</button>
      <button class="button button-danger" data-profile-action="delete" data-profile-id="${profile.id}" ><!--i18n:ui-2f9daa828907b9-->删除</button>
    </div>
    <h3><!--i18n:ui-77426c9420083d-->版本记录</h3>
    <div class="revision-list">
      ${revisions.map((revision) => `
        <button class="revision-row ${revision.id === profile.activeRevisionId ? "is-active" : ""}" data-profile-action="revision" data-profile-id="${profile.id}" data-revision-id="${revision.id}">
          <span>${escapeHtml(revisionLabel(revision))}</span>
          <small>${revision.validation.nativeCoreValidated ? "core validated" : "not validated"} · ${escapeHtml(revision.effectiveSha256.slice(0, 12))}</small>
        </button>
      `).join("") || "<div class=\"empty-state\"><!--i18n:ui-486816d5751fba-->暂无版本</div>"}
    </div>
    ${summary?.warnings.length ? `<div class="warning-box">${summary.warnings.map(escapeHtml).join("<br>")}</div>` : ""}
  `;
}

function renderSettings() {
  if (!['settings'].includes(store.view)) return;
  syncProxyCompatibilityPlatform($("#proxy-compatibility-panel")!, store.appInfo?.targetOs, api.systemProxyCompatibility, errorMessage);
  if (!store.settings) return;
  themeController.sync(store.settings.theme);
  ($("#settings-mode") as HTMLSelectElement).value = store.settings.networkMode;
  document.querySelectorAll<HTMLInputElement>('[name="settings-network-mode"]').forEach((radio) => { radio.checked = radio.value === store.settings!.networkMode; });
  ($("#settings-mixed-port") as HTMLInputElement).value = String(store.settings.mixedPort);
  ($("#settings-controller-port") as HTMLInputElement).value = String(store.settings.controllerPort);
  const startupSelect = $("#settings-startup-mode") as HTMLSelectElement;
  const savedStartupMode = startupModeFromSettings(store.settings);
  const legacyOption = startupSelect.querySelector<HTMLOptionElement>('[value="custom"]')!;
  legacyOption.hidden = savedStartupMode !== "custom";
  legacyOption.disabled = savedStartupMode !== "custom";
  startupSelect.value = startupModeDraft ?? savedStartupMode;
  ($("#settings-global-traffic") as HTMLInputElement).checked =
    store.settings.showGlobalTraffic;
  ($("#settings-auto-check-updates") as HTMLInputElement).checked =
    store.settings.autoCheckUpdates;
  ($("#settings-auto-download-updates") as HTMLInputElement).checked = store.settings.autoDownloadUpdates;
  ($("#settings-retention") as HTMLInputElement).value = String(
    store.settings.diagnosticsRetentionDays,
  );
  ($("#settings-app-log-retention") as HTMLInputElement).value = String(store.settings.appLogRetentionDays);
  renderGlobalTraffic();
  renderAppUpdate();
  renderTunHelper();
  renderSessionResume();
}

function renderAppUpdate() {
  const presentation = describeAppUpdate(appUpdateStatus);
  const newer = appUpdateStatus.info?.available ? appUpdateStatus.info : null;
  $("#sidebar-update-dot")!.hidden = !newer;
  if (newer) {
    setMessage($("#sidebar-update-label")!, "update-card-title", "Serylane " + newer.latestVersion + " 可用", { version: newer.latestVersion });
  } else {
    setMessage($("#sidebar-update-label")!, "ui-651f274470153a", "软件更新");
  }
  renderUpdateNotice();
  setLocalizedText($("#app-update-network-path")!, appUpdateStatus.networkPath && appUpdateStatus.networkPath !== "待确定" ? `网络路径：${appUpdateStatus.networkPath}` : "");
  const lastInstall = $("#app-update-last-install")!;
  lastInstall.textContent = appUpdateStatus.lastInstall ?? "";
  $("#app-update-history")!.hidden = !lastInstall.textContent;
  const attempts = $("#app-update-attempts")!;
  attempts.replaceChildren(...(appUpdateStatus.attempts ?? []).map(attempt => {
    const item = document.createElement("li"); setLocalizedText(item, `${updateSourceLabel(attempt.source)}${attempt.number ? ` · 第 ${attempt.number} 次` : ""}：${attempt.result}${attempt.elapsedMs != null ? ` · ${(attempt.elapsedMs / 1000).toFixed(1)} 秒` : ""}`); return item;
  }));
  attempts.hidden = !attempts.childElementCount;
  setLocalizedText($("#app-update-install")!, presentation.installLabel);
  const state = $("#app-update-state")!;
  setLocalizedText(state, presentation.badge);
  state.classList.toggle("is-hidden", appUpdateStatus.phase === "idle");
  $("#app-update-feedback")!.classList.toggle("is-hidden", appUpdateStatus.phase === "idle");
  state.classList.toggle("is-running", ["current", "ready"].includes(presentation.state));
  state.classList.toggle("is-warning", presentation.state === "available");
  state.classList.toggle("is-error", presentation.state === "failed");
  setLocalizedText($("#app-update-title")!, presentation.label);
  setLocalizedText($("#app-update-message")!, presentation.detail);
  $("#app-update-current")!.textContent =
    store.appInfo?.version ?? store.appUpdate?.currentVersion ?? "—";
  setLocalizedText($("#app-update-latest")!, store.appUpdate?.latestVersion ?? "尚未检查");
  setLocalizedDate($("#app-update-date")!, () => formatDate(store.appUpdate?.publishedAt));
  setLocalizedText($("#app-update-source")!, updateSourceLabel(store.appUpdate?.source));
  const channels = $("#app-update-channels")!;
  channels.replaceChildren(...(store.appUpdate?.channels ?? []).map((channel) => {
    const item = document.createElement("li");
    item.classList.toggle("is-warning", Boolean(channel.error));
    setLocalizedText(item, `${updateSourceLabel(channel.source)} · ${channel.error ?? channel.version ?? "尚未检查"}`);
    return item;
  }));
  channels.classList.toggle("is-hidden", !channels.childElementCount);
  const busy = presentation.busy || appUpdateActionBusy || appUpdateChecking;
  $("#app-update-panel")!.setAttribute("aria-busy", String(busy));
  for (const control of document.querySelectorAll<HTMLInputElement | HTMLSelectElement | HTMLButtonElement>("#update-preferences-form input, #update-preferences-form select, #update-preferences-form button")) control.disabled = busy;

  const checkButton = $("#app-update-check") as HTMLButtonElement;
  checkButton.disabled = busy;
  setLocalizedText(checkButton, appUpdateChecking ? "正在检查…" : "检查更新");
  const openButton = $("#app-update-open") as HTMLButtonElement;
  openButton.classList.toggle("is-hidden", !presentation.canOpen);
  openButton.disabled = !presentation.canOpen || busy;
  openButton.title = presentation.canOpen ? store.appUpdate?.releaseUrl ?? "" : "";
  for (const [id, visible] of [["download", presentation.canDownload], ["install", presentation.canInstall], ["cancel", presentation.state === "downloading"]] as const) {
    const button = $(`#app-update-${id}`) as HTMLButtonElement;
    button.classList.toggle("is-hidden", !visible);
    button.disabled = !visible || (id !== "cancel" && busy);
  }
  $("#app-update-progress")!.classList.toggle("is-hidden", !["downloading", "ready"].includes(presentation.state));
  ($("#app-update-progress-bar") as HTMLProgressElement).value = presentation.progress;
  $("#app-update-progress-text")!.textContent = `${(appUpdateStatus.downloadedBytes / 1048576).toFixed(1)} / ${(appUpdateStatus.totalBytes / 1048576).toFixed(1)} MiB · ${Math.floor(presentation.progress)}%`;

  const notes = $("#app-update-notes") as HTMLDetailsElement;
  const showNotes = Boolean(store.appUpdate?.available && store.appUpdate.notes);
  notes.classList.toggle("is-hidden", !showNotes);
  if (!showNotes) notes.open = false;
  $("#app-update-notes-content")!.textContent = showNotes ? store.appUpdate!.notes : "";
}

function acceptAppUpdate(status: AppUpdateStatus) {
  appUpdateReadRevision++;
  appUpdateStatus = status;
  store.appUpdate = status.info;
  renderAppUpdate();
}

function renderUpdateNotice() {
  const version = backgroundUpdateVersion(appUpdateStatus, dismissedUpdateVersions);
  if (version === displayedUpdateVersion || (version && (document.hidden || app?.hidden))) return;
  displayedUpdateVersion = version;
  if (version) {
    const title = "Serylane " + version + " 可用";
    setMessage($("#app-update-notice-version")!, "update-card-title", title, { version });
    setMessage($("#app-update-announcement")!, "update-card-title", title, { version });
  } else {
    setLocalizedText($("#app-update-announcement")!, "");
  }
  $("#app-update-notice")!.hidden = !version;
}

function dismissUpdateNotice() {
  const version = displayedUpdateVersion;
  if (!version) return;
  dismissedUpdateVersions.add(version);
  renderUpdateNotice();
  void api.dismissAppUpdateNotice(version).catch(() => {});
}

function openUpdateSettings() {
  dismissUpdateNotice();
  navigate("settings");
  requestAnimationFrame(() => {
    const action = describeAppUpdate(appUpdateStatus);
    const button = $<HTMLButtonElement>(action.canInstall ? "#app-update-install" : "#app-update-download")!;
    const target = !button.disabled && !button.classList.contains("is-hidden") ? button : $("#update-heading")!;
    if (target !== button) target.tabIndex = -1;
    target.focus({ preventScroll: true });
    target.scrollIntoView({ block: "center", behavior: "instant" });
  });
}

$("#app-update-notice-open")!.addEventListener("click", openUpdateSettings);
$("#app-update-notice-dismiss")!.addEventListener("click", dismissUpdateNotice);
$("#sidebar-version-link")!.addEventListener("click", openUpdateSettings);

async function checkForAppUpdate() {
  if (appUpdateChecking || appUpdateActionBusy || describeAppUpdate(appUpdateStatus).busy) return;
  appUpdateChecking = true;
  appUpdateStatus = { ...appUpdateStatus, phase: "checking", error: null };
  renderAppUpdate();
  try {
    const result = await api.checkAppUpdate();
    acceptAppUpdate(result);
    toast(describeAppUpdate(result).label, "info");
  } catch (error) {
    const detail = errorMessage(error);
    try { acceptAppUpdate(await api.appUpdateStatus()); }
    catch { acceptAppUpdate({ ...appUpdateStatus, phase: "failed", info: null, error: detail }); }
    if (appUpdateStatus.phase !== "checking") toast(detail, "error");
  } finally {
    appUpdateChecking = false;
    renderAppUpdate();
  }
  maybeAutoDownload();
}

async function downloadAppUpdate() {
  if (appUpdateActionBusy || appUpdateChecking || !describeAppUpdate(appUpdateStatus).canDownload || !store.appUpdate) return;
  const version = store.appUpdate.latestVersion;
  const operationId = ++appUpdateOperationId;
  appUpdateActionBusy = true;
  appUpdateStatus = { ...appUpdateStatus, phase: "downloading", error: null, downloadedBytes: 0 };
  renderAppUpdate();
  const poll = window.setInterval(async () => {
    if (appUpdatePollBusy) return;
    appUpdatePollBusy = true;
    try {
      const status = await api.appUpdateStatus();
      // A late polling reply must not overwrite a completed command response.
      if (shouldAcceptUpdatePoll(appUpdateStatus, status, operationId, appUpdateOperationId, appUpdateActionBusy)) acceptAppUpdate(status);
    } catch { /* The command below reports the final native error. */ }
    finally { appUpdatePollBusy = false; }
  }, 400);
  try {
    acceptAppUpdate(await api.downloadAppUpdate(version));
    toast("更新包已验证；可在方便时确认安装", "success");
  } catch (error) {
    try { acceptAppUpdate(await api.appUpdateStatus()); }
    catch { acceptAppUpdate({ ...appUpdateStatus, phase: "failed", error: errorMessage(error) }); }
    if (appUpdateStatus.phase !== "cancelled") toast(errorMessage(error), "error");
  } finally {
    window.clearInterval(poll);
    appUpdateActionBusy = false;
    renderAppUpdate();
  }
}

function maybeAutoDownload() {
  const { phase, taskId, info } = appUpdateStatus;
  if (phase !== "available" || !info?.available || !taskId || taskId === startedAutoDownload
    || appUpdateChecking || appUpdateActionBusy || appLifecycle.paused || !store.settings?.autoDownloadUpdates) return;
  startedAutoDownload = taskId;
  void downloadAppUpdate();
}

async function refreshAppUpdateStatus() {
  if (appUpdateActionBusy || appUpdateChecking || appLifecycle.paused) return;
  const revision = ++appUpdateReadRevision;
  try {
    const status = await api.appUpdateStatus();
    if (revision === appUpdateReadRevision && !appUpdateActionBusy && !appUpdateChecking) {
      acceptAppUpdate(status);
      maybeAutoDownload();
    }
  } catch { /* Startup and its failures are independent of the WebView's availability. */ }
}

function tunHelperStateLabel(state: TunHelperStatus["state"] | undefined): string {
  const labels: Record<TunHelperStatus["state"], string> = {
    unsupported: "当前不可用",
    not_installed: "未安装",
    requires_approval: "等待批准",
    ready: "已就绪",
    checking: "正在确认服务",
    outdated: "需要更新",
    unreachable: "连接异常",
    needs_repair: "需要重新关联",
    invalid_installation: "安装包未满足 TUN 要求",
  };
  return state ? labels[state] : "正在检查";
}

function renderTunHelper() {
  const helper = store.tunHelper;
  const state = helper?.state;
  const windows = store.appInfo?.targetOs === "windows";
  const macos = store.appInfo?.targetOs === "macos";
  const stateElement = $("#tun-helper-state")!;
  stateElement.textContent = windows && state === "requires_approval" ? "需要管理员权限" : tunHelperStateLabel(state);
  stateElement.classList.toggle("is-running", state === "ready");
  stateElement.classList.toggle(
    "is-warning",
    state === "requires_approval" || state === "outdated" || state === "unreachable",
  );
  $("#tun-panel-heading")!.textContent = windows ? "Windows TUN 权限" : macos ? "macOS TUN 权限服务" : "TUN 平台支持";
  $("#network-mode-help")!.textContent = windows
    ? "Windows TUN 需要先从托盘退出应用，再右键以管理员身份运行。关闭窗口会保留托盘运行；停止内核或退出应用才会关闭 TUN。使用系统代理前，请先关闭其他代理客户端的系统代理。"
    : macos ? "首次使用需安装并批准 TUN 权限服务；预检通过后才切换模式。服务正在检查时请稍候；升级后若提示重新关联，请先停止代理，再点击“重新关联辅助服务”；系统拒绝授权时请在登录项与扩展中允许。"
    : "Linux 暂未提供 TUN 网络接管。可使用本地端口或系统代理。";
  $("#tun-helper-title")!.textContent = windows
    ? state === "ready" ? "管理员会话已就绪" : "以管理员身份运行后可开启 TUN"
    : !macos ? "此平台尚未提供 TUN 网络接管" : state === "ready" ? "TUN 辅助服务已就绪" : tunHelperStateLabel(state);
  const tunUnsupported = store.appInfo?.targetOs === "linux" || helper?.supported === false;
  ($('[name="settings-network-mode"][value="tun"]') as HTMLInputElement).disabled = tunUnsupported;
  ($('#settings-mode option[value="tun"]') as HTMLOptionElement).disabled = tunUnsupported;
  $("#tun-helper-message")!.textContent =
    helper?.message ?? "正在读取当前系统的 TUN 运行方式。";
  $("#tun-helper-protocol-label")!.textContent = windows ? "运行方式" : "辅助服务 / 协议";
  $("#tun-helper-protocol")!.textContent = windows ? "管理员会话（无常驻服务）" : helper?.protocolVersion
    ? `${helper.helperVersion ?? "版本尚未读取"} · 协议 v${helper.protocolVersion}`
    : "尚未读取";
  $("#tun-helper-runtime")!.textContent = helper?.runtimeRunning
    ? `运行中 · PID ${helper.runtimePid ?? "—"}`
    : state === "checking" || state === "unreachable" ? "待确认" : !helper?.supported ? "此平台未提供" : "未运行";
  const running = store.runtime?.phase === "running";
  const install = $("#tun-helper-install") as HTMLButtonElement;
  const repair = $("#tun-helper-repair") as HTMLButtonElement;
  const open = $("#tun-helper-open-settings") as HTMLButtonElement;
  const uninstall = $("#tun-helper-uninstall") as HTMLButtonElement;
  install.classList.toggle("is-hidden", !macos || state !== "not_installed");
  repair.classList.toggle(
    "is-hidden",
    !macos || (state !== "outdated" && state !== "unreachable" && state !== "needs_repair"),
  );
  open.classList.toggle("is-hidden", !macos || (state !== "requires_approval" && state !== "unreachable"));
  uninstall.classList.toggle(
    "is-hidden",
    !macos || !state || state === "unsupported" || state === "not_installed",
  );
  const helperBusy = networkModeSwitching || runtimeActionInFlight || settingsSaving || !canStartRuntime(store.runtime);
  install.disabled = helperBusy;
  repair.textContent = "重新关联辅助服务";
  repair.disabled = helperBusy || running;
  open.disabled = networkModeSwitching;
  uninstall.disabled = helperBusy || running;
}

const systemAppearance = window.matchMedia("(prefers-color-scheme: dark)");
const themeController = new ThemeController({
  systemDark: () => systemAppearance.matches,
  persist: async (theme) => {
    const settings = await api.setTheme(theme);
    if (!isThemePreference(settings.theme)) throw new Error("保存主题返回了无效设置");
    // A theme response must not overwrite unrelated settings updated meanwhile.
    store.settings = store.settings ? { ...store.settings, theme: settings.theme } : settings;
    return settings.theme;
  },
  render: renderAppearance,
});

function renderAppearance(snapshot: ThemeSnapshot) {
  const root = document.documentElement;
  root.dataset.theme = snapshot.resolved;
  root.dataset.themePreference = snapshot.selected;
  root.style.colorScheme = themeColorScheme(snapshot.resolved);
  const meta = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');
  if (meta) meta.content = { light: "#f5f5f7", dark: "#1e1f22", purple: "#191222" }[snapshot.resolved];
  const busy = snapshot.saving || settingsSaving;
  document.querySelectorAll<HTMLButtonElement>("[data-theme-choice]").forEach((button) => {
    const selected = button.dataset.themeChoice === snapshot.selected;
    button.setAttribute("aria-checked", String(selected));
    button.tabIndex = selected ? 0 : -1;
    // Keep focus on a radio while a write is pending; event handlers reject re-entry.
    button.disabled = !store.settings;
    button.setAttribute("aria-disabled", String(busy || !store.settings));
  });
  $(".appearance-grid")!.setAttribute("aria-busy", String(snapshot.saving));
  const submit = document.querySelector<HTMLButtonElement>('#settings-form button[type="submit"]');
  if (submit) submit.disabled = busy || runtimeActionInFlight || networkModeSwitching;
  setLocalizedText($("#appearance-status")!, snapshot.saving
    ? "正在保存外观…"
    : appearanceFeedback || (snapshot.selected === "system" ? "外观跟随系统" : "外观已自动保存"));
}

async function selectTheme(preference: ThemePreference) {
  if (!store.settings || settingsSaving || themeController.snapshot.saving) return;
  appearanceFeedback = "";
  try {
    await themeController.select(preference);
    themeController.refresh();
  } catch (error) {
    appearanceFeedback = "保存失败，已恢复此前外观，请重试。";
    toast(errorMessage(error), "error");
    themeController.refresh();
  }
}

systemAppearance.addEventListener("change", () => {
  appearanceFeedback = "";
  themeController.refresh();
});

document.querySelectorAll<HTMLButtonElement>("[data-theme-choice]").forEach((button) => {
  button.addEventListener("click", () => {
    const preference = button.dataset.themeChoice;
    if (isThemePreference(preference)) void selectTheme(preference);
  });
  button.addEventListener("keydown", (event) => {
    const buttons = [...document.querySelectorAll<HTMLButtonElement>("[data-theme-choice]")];
    const current = buttons.indexOf(button);
    let next: number;
    if (event.key === "ArrowRight" || event.key === "ArrowDown") next = (current + 1) % buttons.length;
    else if (event.key === "ArrowLeft" || event.key === "ArrowUp") next = (current + buttons.length - 1) % buttons.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = buttons.length - 1;
    else return;
    event.preventDefault();
    if (settingsSaving || themeController.snapshot.saving || buttons[next].disabled) return;
    buttons[next].focus();
    const preference = buttons[next].dataset.themeChoice;
    if (isThemePreference(preference)) void selectTheme(preference);
  });
});
themeController.refresh();

function refreshRuntimeOnly(allowDuringRuntimeAction = false) {
  const context = `${dataContext()}/${allowDuringRuntimeAction}`;
  return pageReads.run('runtime', context, async () => {
    if (context !== `${dataContext()}/${allowDuringRuntimeAction}`) return;
    try { await performRuntimeRead(allowDuringRuntimeAction); }
    catch (error) {
      // Keep background reads quiet; an explicit write must report ambiguity.
      if (allowDuringRuntimeAction) throw error;
    }
  });
}
async function performRuntimeRead(allowDuringRuntimeAction: boolean) {
  const requestedDuringWrite = runtimeActionInFlight || networkModeSwitching || settingsSaving || manualModeSwitching;
  if (requestedDuringWrite && !allowDuringRuntimeAction) return;
  const requestedRevision = runtimeMutationRevision;
  const requestedControl = proxyControlSnapshot;
  const requestedSequence = ++runtimeReadSequence;
  let runtime: RuntimeStatus, systemProxy: SystemProxyStatus;
  try {
    [runtime, systemProxy] = await Promise.all([api.runtime(), api.systemProxy()]);
  } catch (error) {
    if (requestedRevision === runtimeMutationRevision && requestedSequence === runtimeReadSequence) {
      proxyReadIssue = errorMessage(error);
      localRouting.invalidate?.();
      renderHeader(); renderOverview();
    }
    throw error;
  }
  if (requestedRevision !== runtimeMutationRevision || requestedSequence !== runtimeReadSequence
    || (!allowDuringRuntimeAction && (runtimeActionInFlight || networkModeSwitching || settingsSaving || manualModeSwitching))) return;
  // A stale runtime read must not issue a helper request or delay System Proxy.
  refreshHelperStatus();
  const proxyChanged = store.runtime?.phase !== runtime.phase || store.runtime?.pid !== runtime.pid || store.systemProxy?.active !== systemProxy.active;
  if (requestedControl && proxyControlSnapshot?.serial === requestedControl.serial
    && ((requestedControl.network.active || requestedControl.network.state === "local_only") && runtime.phase !== "running"
      || requestedControl.network.systemProxyActive && !systemProxy.active)) {
    // A fresh, contradictory runtime observation reduces confidence; it does
    // not change the common action result or perform a second mutation.
    staleNetworkProjectionSerial = requestedControl.serial;
  }
  store.runtime = runtime;
  proxyReadIssue = '';
  invalidateNodeDetailsContext();
  store.systemProxy = systemProxy;
  if (runtime.phase !== "running") {
    store.networkSafety = null;
    store.proxies = null;
    overviewNodeDetails = {};
    proxyReadSequence++;
    renderProxies();
  } else if (store.proxies && !currentAiProxySnapshot()) {
    // A pid/start-time change can go directly from running to running. Do not
    // retain an Applied badge from the previous core while the next read loads.
    renderOpenAiPolicy();
  }
  renderTunHelper();
  renderHeader();
  renderOverview();
  renderSubscriptions();
  if (proxyChanged && !requestedDuringWrite) void refreshProxyControls();
  void refreshConnectionFeedback();
}

async function refreshAfterNativeStop(success: boolean) {
  // Our own writes already hold their lock through readback. A tray/native
  // Stop needs the same invalidation while the visible window is otherwise idle.
  if (appLifecycle.paused || proxyControlsPending() || runtimeActionInFlight || networkModeSwitching || settingsSaving || manualModeSwitching || domainRouteChanging) return;
  proxyStopIssue = success ? '' : '代理停止或清理未完成，请查看日志并重试停止';
  runtimeMutationRevision++;
  localRouting.invalidate();
  await refreshRuntimeOnly();
  await localRouting.refresh(true);
  void refreshSessionResume(true);
}

async function runProxyControl(request: ProxyControlRequest) {
  if (proxyControlsPending() || runtimeActionInFlight || networkModeSwitching || settingsSaving || manualModeSwitching || domainRouteChanging) return;
  connectionFeedback.clearIssue();
  proxyStopIssue = '';
  networkModeSwitching = request.action === "switch";
  runtimeActionInFlight = true;
  runtimeActivity = request.action === "start" ? "starting" : request.action === "stop" ? "stopping" : request.action === "refresh" ? "refreshing" : "switching";
  runtimeMutationRevision++;
  localRouting.invalidate();
  renderHeader(); renderOverview(); renderAppearance(themeController.snapshot);
  let issue: ReturnType<typeof friendlyError> | null = null;
  let result: ProxyControlSnapshot | null = null;
  try {
    result = await api.proxyControlAction(request);
    acceptProxyControl(result);
  } catch (error) {
    issue = friendlyError(error);
    if (request.action === "stop" && proxyControlSnapshot?.network.label === "关闭未完成") proxyStopIssue = errorMessage(error);
  } finally {
    try {
      store.settings = await api.settings().catch(() => store.settings!);
      await refreshRuntimeOnly(true);
      await refreshConnectionFeedback();
      if (request.action !== "refresh" && result?.network.active && (store.runtime?.phase !== "running" || (result.network.systemProxyActive && !store.systemProxy?.active))) {
        issue ??= { title: "操作后状态待确认", description: "网络接管状态已变化，请刷新核对。本次未自动重启代理。", action: "refresh", details: "" };
      }
    } catch (error) {
      issue ??= friendlyError(error);
    } finally {
      runtimeActionInFlight = false;
      networkModeSwitching = false;
      runtimeActivity = null;
      runtimeMutationRevision++;
      localRouting.invalidate();
      renderHeader(); renderOverview(); renderAppearance(themeController.snapshot);
      if (issue) {
        connectionFeedback.showError({ userMessage: issue });
        if (issue.action === "profiles") navigate("profiles");
      }
    }
    await localRouting.refresh(true);
    void refreshSessionResume(true);
    void refreshBase();
  }
}

async function startRuntime(mode: RuntimeStartMode) {
  return runProxyControl({ action: "start", mode: mode === "previous" ? undefined : mode });
}

async function stopRuntime() {
  return runProxyControl({ action: "stop" });
}

function toggleGlobalNetworkMode(mode: "system_proxy" | "tun") {
  if (!store.settings || !store.activeProfile) return;
  const presentation = currentProxyPresentation();
  const active = mode === "system_proxy" ? presentation.systemProxyActive : presentation.tunActive;
  void runProxyControl(networkToggleIntent(mode, active));
}

async function switchNetworkMode(mode: NetworkMode) {
  return runProxyControl({ action: "switch", mode });
}

async function ensureTunHelperReady(): Promise<boolean> {
  const result = await prepareTunForStart({
    platform: store.appInfo?.targetOs ?? "unknown",
    status: api.tunHelperStatus,
    install: api.installTunHelper,
    openApproval: api.openTunHelperSettings,
    prepare: api.prepareTun,
    observed(helper) { store.tunHelper = helper; renderTunHelper(); },
  });
  if (result.kind === "ready") {
    toast("TUN 权限与配置检查通过；尚未切换网络", "info");
    return true;
  }
  if (result.kind === "failed") {
    const issue = friendlyError(result.error);
    connectionFeedback.showError({ userMessage: { ...issue, title: "TUN 预检尚未通过", description: `${issue.description} 本次尚未切换网络模式。` } });
  } else {
    const helper = result.status;
    connectionFeedback.showError({ userMessage: {
      title: helper.state === "invalid_installation" ? "此安装包暂未满足 TUN 要求" : helper.state === "needs_repair" ? "辅助服务需要重新关联" : helper.state === "requires_approval" ? "TUN 还需要系统授权" : !helper.supported ? "当前平台尚未支持 TUN" : "TUN 服务尚未就绪",
      description: `${helper.message} 本次未切换网络模式。`,
      action: helper.state === "invalid_installation" ? "diagnostics" : ["unreachable", "checking"].includes(helper.state) ? "refresh" : "settings",
      details: helper.lastError ?? "",
    } });
    if (["requires_approval", "invalid_installation", "needs_repair", "outdated"].includes(helper.state)) navigate("settings");
  }
  return false;
}

async function switchRoutingMode(mode: "global" | "rule" | "direct") {
  const active = store.activeProfile;
  if (!active) {
    toast("请先创建并激活订阅", "error");
    navigate("profiles");
    return;
  }
  const details = await action(
    mode === "global" ? "已切换为全局代理" : mode === "direct" ? "已切换为直连" : "已切换为规则模式",
    () => api.setProfileRoutingMode(active.profile.id, mode),
  );
  if (!details) return;
  store.activeProfile = details;
  if (store.selectedProfile?.profile.id === details.profile.id) {
    store.selectedProfile = details;
  }
  renderOverview();
  renderProfiles();
  renderManualMode();
  renderProxies();
  await refreshBase();
}

function currentSubscriptionDownload(): DownloadOptions {
  return downloadOptions(
    ($("#subscription-download-path") as HTMLSelectElement).value,
    ($("#subscription-proxy-port") as HTMLInputElement).value.trim(),
  );
}

function renderSubscriptionTasks() {
  const list = $("#subscription-task-list")!;
  const active = [...subscriptionTasks.values()].filter(t => t.operation !== "import");
  list.hidden = active.length === 0;
  const ids = new Set(active.map(t => t.id));
  for (const child of Array.from(list.children)) {
    if (!ids.has((child as HTMLElement).dataset.taskId ?? "")) child.remove();
  }
  for (const task of active) {
    let row = Array.from(list.children).find(child => (child as HTMLElement).dataset.taskId === task.id) as HTMLElement | undefined;
    if (!row) {
      row = document.createElement("div"); row.dataset.taskId = task.id;
      const text = document.createElement("span");
      const cancel = document.createElement("button");
      cancel.className = "button button-quiet"; cancel.type = "button";
      cancel.addEventListener("click", () => void cancelSubscriptionTask(task.id, cancel));
      row.append(text, cancel); list.append(row);
    }
    const text = row.querySelector("span")!;
    const name = store.subscriptions.find(s => s.profile.id === task.profileId)?.profile.displayName ?? "订阅";
    setLocalizedText(text, name + "：" + taskDescription(task));
    const cancel = row.querySelector("button")!;
    cancel.hidden = ["completed", "failed", "cancelled"].includes(task.phase);
    setLocalizedText(cancel, subscriptionCancellationPending.has(task.id) ? "正在结束…" : "取消更新");
    cancel.disabled = !task.canCancel || subscriptionCancellationPending.has(task.id);
  }
}

async function cancelSubscriptionTask(id: string, button: HTMLButtonElement) {
  if (subscriptionCancellationPending.has(id)) return;
  subscriptionCancellationPending.add(id);
  button.disabled = true;
  const current = () => button.id === "managed-subscription-abort"
    ? subscriptionImportTaskId === id
    : button.isConnected && button.closest<HTMLElement>("[data-task-id]")?.dataset.taskId === id;
  try {
    const accepted = await api.cancelSubscriptionTask(id);
    if (current()) setLocalizedText(button, accepted ? "正在取消…" : "正在完成保存…");
  } catch {
    subscriptionCancellationPending.delete(id);
    if (!current()) return;
    const task = subscriptionTasks.get(id);
    button.disabled = !task?.canCancel;
    if (task?.canCancel) toast("取消请求未送达，请重试；任务仍在后台处理", "info");
  }
}

async function runSubscriptionTask<T>(
  operation: "import" | "refresh",
  invoke: (id: string, download: DownloadOptions) => Promise<T>,
): Promise<T> {
  const download = currentSubscriptionDownload();
  const id = crypto.randomUUID();
  if (operation === "import") subscriptionImportTaskId = id;
  const stop = observeSubscriptionTask(id, api.subscriptionTask, task => {
    subscriptionTasks.set(id, task);
    if (operation === "import" && subscriptionImportTaskId === id) {
      setLocalizedText($("#managed-subscription-import-status")!, taskDescription(task));
      const abort = $("#managed-subscription-abort") as HTMLButtonElement;
      abort.hidden = false;
      abort.disabled = !task.canCancel || subscriptionCancellationPending.has(id);
      if (!sourceText(abort).includes("正在取消")) setLocalizedText(abort, task.canCancel ? "取消添加" : "正在完成…");
      renderSubscriptionImportVisibility();
    }
    renderSubscriptionTasks();
  });
  try { return await invoke(id, download); }
  finally {
    stop();
    // The import receipt is authoritative; an optional progress read must
    // not hold its success, draft reset, or controls after the write settles.
    const finalTask = operation === "refresh" ? await api.subscriptionTask(id).catch(() => null) : null;
    if (finalTask) {
      for (const [oldId, old] of subscriptionTasks) if (oldId !== id && old.profileId === finalTask.profileId && ["completed", "failed", "cancelled"].includes(old.phase)) subscriptionTasks.delete(oldId);
      subscriptionTasks.set(id, finalTask);
      for (const [oldId, old] of subscriptionTasks) {
        if (subscriptionTasks.size <= 12) break;
        if (["completed", "failed", "cancelled"].includes(old.phase)) subscriptionTasks.delete(oldId);
      }
    } else subscriptionTasks.delete(id);
    subscriptionCancellationPending.delete(id);
    if (subscriptionImportTaskId === id) {
      subscriptionImportTaskId = null;
      const abort = $("#managed-subscription-abort") as HTMLButtonElement;
      abort.hidden = true; abort.disabled = true; setLocalizedText(abort, "取消添加");
    }
    renderSubscriptionTasks();
  }
}

function refreshSubscriptionTracked(profileId: string) {
  return runSubscriptionTask("refresh", (id, download) => api.refreshProfile(profileId, id, download));
}

async function createSubscription(
  name: string,
  url: string,
  userAgent: string,
  generateOpenAi: boolean,
  activateAfterImport: boolean,
) {
  if (subscriptionImporting) {
    toast("已有订阅正在导入，请等待当前校验完成", "info");
    return;
  }
  subscriptionImporting = true;
  const request = ++subscriptionImportRevision;
  const form = $<HTMLFormElement>("#managed-subscription-form")!;
  const fields = $<HTMLFieldSetElement>("#managed-subscription-fields")!;
  const button = $<HTMLButtonElement>("#managed-subscription-import-button")!;
  const add = $<HTMLButtonElement>("#subscriptions-add")!;
  const dialog = $<HTMLDialogElement>("#managed-subscription-panel")!;
  const status = $("#managed-subscription-import-status")!;
  const feedback = $("#subscriptions-feedback")!;
  const requestedViewRevision = viewNavigationRevision;
  const requestedDialogRevision = subscriptionDialogRevision;
  fields.disabled = true;
  form.setAttribute("aria-busy", "true");
  button.setAttribute("aria-busy", "true");
  setLocalizedText(button, "正在处理…");
  feedback.hidden = true;
  status.className = "import-status is-loading";
  setLocalizedText(status, "正在准备订阅下载；连接、校验和保存进度会在这里显示。");
  renderSubscriptionImportVisibility();
  let result: Awaited<ReturnType<typeof api.createSubscriptionProfile>>;
  try {
    result = await runSubscriptionTask("import", (id, download) => api.createSubscriptionProfile(
      name, url, userAgent, generateOpenAi, activateAfterImport, id, download,
    ));
  } catch (error) {
    const message = errorMessage(error);
    status.className = "import-status is-error";
    status.textContent = message;
    if (!dialog.open) {
      feedback.hidden = false;
      feedback.className = "subscription-feedback is-warning";
      setLocalizedText(feedback, `${message} 已保留草稿，打开「添加订阅」可重试。`);
    }
    toast(message, "error");
    return;
  } finally {
    subscriptionImporting = false;
    fields.disabled = false;
    form.setAttribute("aria-busy", "false");
    button.setAttribute("aria-busy", "false");
    setLocalizedText(button, "验证并添加");
    renderSubscriptionImportVisibility();
  }

  // A confirmed save (or duplicate receipt) ends the draft. The subsequent
  // list read is independent and may not close/rewrite a newer dialog.
  const mayFocusCard = dialog.open && requestedDialogRevision === subscriptionDialogRevision && requestedViewRevision === viewNavigationRevision;
  const description = describeSubscriptionImport(result);
  form.reset();
  const advanced = form.querySelector("details");
  if (advanced) advanced.open = false;
  subscriptionDraftInitialized = false;
  status.textContent = "";
  closeSubscriptionForm();
  const settledDialogRevision = subscriptionDialogRevision;
  feedback.hidden = false;
  feedback.className = `subscription-feedback${description.warning ? " is-warning" : ""}`;
  feedback.textContent = description.text;
  toast(description.text, description.warning ? "info" : "success");

  let focusMoved = false;
  const trackFocus = (event: FocusEvent) => {
    if (event.target !== add && event.target !== document.body) focusMoved = true;
  };
  if (mayFocusCard) document.addEventListener("focusin", trackFocus);
  try {
    if (!await refreshBase()) throw new Error("订阅列表尚未更新");
    if (request !== subscriptionImportRevision) return;
    const imported = subscriptionWindow
      ? store.subscriptions.findIndex(item => item.profile.id === result.profile.id) : -1;
    const revealAllowed = () => mayFocusCard && !focusMoved && store.view === "subscriptions" &&
      viewNavigationRevision === requestedViewRevision && subscriptionDialogRevision === settledDialogRevision;
    if (subscriptionWindow && imported >= 0 && revealAllowed()) subscriptionWindow.reveal(imported);
    const card = Array.from(document.querySelectorAll<HTMLElement>("[data-subscription-id]"))
      .find((item) => item.dataset.subscriptionId === result.profile.id);
    if (store.view === "subscriptions" && !card && (imported < 0 || revealAllowed())) throw new Error("订阅列表尚未更新");
    if (card && revealAllowed()) {
      card.focus({ preventScroll: true });
      card.scrollIntoView({ block: "nearest" });
    }
  } catch {
    if (request === subscriptionImportRevision) feedback.textContent += " 列表状态未能刷新，请点击「刷新列表」；无需重复添加。";
  } finally {
    if (mayFocusCard) document.removeEventListener("focusin", trackFocus);
  }
}

async function createInline() {
  const name = ($("#inline-name") as HTMLInputElement).value.trim();
  const source = ($("#yaml-source") as HTMLTextAreaElement).value.trim();
  if (!name || !source) {
    toast("请填写名称和 YAML 配置", "error");
    return;
  }
  const result = await action("配置已创建、校验并激活", () =>
    api.createInlineProfile(name, source),
  );
  if (!result) return;
  await refreshBase();
  store.selectedProfile = await api.profileDetails(result.profile.id);
  renderProfiles();
  revealProfile(result.profile.id);
}

async function deleteProfileConfirmed(profileId: string, returnFocus: HTMLElement): Promise<boolean> {
  const profile = store.profiles.find(p => p.id === profileId);
  const active = store.activeProfile?.profile.id === profileId;
  if (!await confirmAction({ title: active ? "停止并删除当前配置？" : "删除配置？", message: `删除“${profile?.displayName ?? '此配置'}”及其本地版本记录。${active ? '会停止当前代理并恢复由 Serylane 接管的系统代理设置；不会自动选用其他订阅。' : '不影响当前正在使用的其他配置。'}本地原始 YAML 文件及 Codex 路由接入设置保持不变。`, confirmLabel: active ? "停止并删除" : "确认删除", returnFocus })) return false;
  runtimeMutationRevision++; manualModeSwitching = true; proxyReadSequence++;
  try {
    const deleted = await action("", async () => { await api.deleteProfile(profileId); return true; });
    return deleted === true;
  } finally {
    manualModeSwitching = false; runtimeMutationRevision++; await refreshBase();
  }
}

async function handleProfileAction(target: HTMLElement) {
  const actionName = target.dataset.profileAction;
  const profileId = target.dataset.profileId;
  if (!actionName || !profileId) return;
  if (actionName === "activate") {
    await action("配置已激活", () => api.activateProfile(profileId));
  } else if (actionName === "refresh") {
    await action("订阅已更新", () => refreshSubscriptionTracked(profileId));
  } else if (actionName === "rollback") {
    await action("已回滚到上一稳定版本", () => api.rollbackProfile(profileId));
  } else if (actionName === "delete") {
    if (!await deleteProfileConfirmed(profileId, target)) return;
    store.selectedProfile = null;
  } else if (actionName === "revision") {
    await action("指定版本已激活", () =>
      api.activateProfile(profileId, target.dataset.revisionId),
    );
  }
  await refreshBase();
  if (actionName !== "delete") {
    store.selectedProfile = await api.profileDetails(profileId);
  }
  renderProfiles();
}

async function runNetworkSafetyCheck() {
  if (store.runtime?.phase !== "running") {
    toast("请先启动 Mihomo，再执行本地代理安全检查", "info");
    return;
  }
  const report = await action("", () => api.networkSafety());
  if (!report) return;
  store.networkSafety = report;
  renderSubscriptions();
  const summary = report.checks
    .map((check) => `${check.target} ${check.actualStatus ?? "失败"}`)
    .join(" · ");
  toast(report.warnings?.length
    ? `基础联网正常；${report.warnings.join("；")}`
    : `代理安全预检通过：${summary}`, report.warnings?.length ? "info" : "success");
}

async function refreshAllSubscriptions() {
  if (subscriptionRefreshing.size) {
    toast("已有订阅正在刷新，请稍后再试", "info");
    return;
  }
  if (!store.subscriptions.length) {
    toast("当前没有远程订阅", "info");
    return;
  }
  const button = $("#subscriptions-refresh-all") as HTMLButtonElement;
  button.disabled = true;
  setLocalizedText(button, "正在刷新…");
  let updated = 0;
  let failed = 0;
  const subscriptionIds = store.subscriptions.map(({ profile }) => profile.id);
  for (const id of subscriptionIds) subscriptionRefreshing.add(id);
  renderSubscriptions();
  try {
    for (const id of subscriptionIds) {
      try {
        const result = await refreshSubscriptionTracked(id);
        if (result.updated) updated += 1;
      } catch {
        failed += 1;
      } finally {
        subscriptionRefreshing.delete(id);
      }
    }
    toast(failed ? `刷新完成：${failed} 个失败，请查看对应订阅；${updated} 个配置有更新` : `订阅检查完成，${updated} 个配置有更新`, failed ? "error" : "success");
  } finally {
    for (const id of subscriptionIds) subscriptionRefreshing.delete(id);
    button.disabled = false;
    setLocalizedText(button, "刷新全部");
    await refreshBase();
  }
}

async function handleSubscriptionAction(target: HTMLElement) {
  const actionName = target.dataset.subscriptionAction;
  const profileId = target.dataset.profileId;
  if (!actionName || !profileId) return;
  if (actionName === "more") {
    const row = target.closest("tbody")?.querySelector<HTMLTableRowElement>(".sub-details-row");
    if (row && row.id === target.getAttribute("aria-controls")) {
      row.hidden = !row.hidden;
      target.setAttribute("aria-expanded", String(!row.hidden));
      if (subscriptionWindow) renderSubscriptions();
    }
    return;
  }
  // The editor owns this action; opening it must not trigger a background list read.
  if (actionName === "edit" || subscriptionRefreshing.has(profileId) || subscriptionActivating === profileId) return;
  if (actionName === "versions") {
    await openProfile(target, profileId, true);
    return;
  }
  if (actionName === "openai-generate") {
    await startOpenAiGeneration(profileId);
    return;
  }
  if (actionName === "openai-cancel") {
    await cancelOpenAiGeneration();
    return;
  }
  if (actionName === "refresh") {
    subscriptionRefreshing.add(profileId);
    renderSubscriptions();
    try {
      await action("订阅检查完成，用量以服务商返回信息为准", () => refreshSubscriptionTracked(profileId));
    } finally {
      subscriptionRefreshing.delete(profileId);
      renderSubscriptions();
    }
  } else if (actionName === "activate") {
    if (subscriptionActivating || store.activeProfile?.profile.id === profileId) return;
    subscriptionActivating = profileId;
    renderSubscriptions();
    try {
      const result = await action("", () => api.activateProfile(profileId));
      if (result) {
        // A base read started before the write is not evidence that the new selection is effective.
        runtimeMutationRevision++;
        const fresh = await refreshBase();
        if (fresh && store.activeProfile?.profile.id === profileId) toast("订阅已激活", "success");
        else toast(message("ui-sub-table-verify") ?? "选用已提交，请刷新列表核对当前订阅。", "info");
      }
    } finally { subscriptionActivating = null; renderSubscriptions(); }
    return;
  } else if (actionName === "delete") {
    if (!await deleteProfileConfirmed(profileId, target)) return;
    toast("订阅删除成功", "success", "top-right");
  }
  await refreshBase();
}

function openAiTaskPhaseLabel(task: OpenAiPolicyTask): string {
  const labels: Record<OpenAiPolicyTask["phase"], string> = {
    idle: "等待创建",
    preparing: "准备独立检测环境",
    checking: "检测 OpenAI 可达性",
    rechecking: "复测连通性",
    applying: "校验并应用配置",
    completed: "配置已生成",
    failed: "生成失败",
    cancelled: "任务已停止",
  };
  return labels[task.phase];
}

function renderOpenAiPolicy() {
  if (!['proxies'].includes(store.view)) return;
  const container = $("#openai-policy-card");
  if (!container || healthInteraction) return;
  const health = aiHealth.view();
  const active = store.activeProfile;
  const context = nodeSelectionContext();
  if (aiNodeDraft && aiNodeDraft.context !== context) aiNodeDraft = null;
  if (!active) {
    const empty = `
      <div class="openai-policy-empty" data-render-key="policy-empty">
        <span class="openai-mark">AI</span>
        <div><h3><!--i18n:ui-7a4d4aceddd19e-->OpenAI 自动灾备</h3><p><!--i18n:ui-46d2efa9ad2552-->激活一个包含显式节点的订阅后即可生成。</p></div>
      </div>`;
    if (openAiPolicyMarkup !== empty) stableMarkup(container, empty);
    openAiPolicyMarkup = empty;
    return;
  }
  const pending = currentNodeSelection();
  const healthLoading = health.starting || health.running && !health.cancelling;
  const resultsOpen = container.querySelector('.ai-health-results details')?.hasAttribute('open') ?? false;

  const policy = active.profile.openaiPolicy;
  const task = store.openAiTask;
  const taskForActive = task?.profileId === active.profile.id;
  const running = Boolean(taskForActive && task?.running);
  const anotherTaskRunning = Boolean(task?.running && !taskForActive);
  const runningProfileName = anotherTaskRunning
    ? store.subscriptions.find((subscription) => subscription.profile.id === task?.profileId)
        ?.profile.displayName ?? "其他订阅"
    : null;
  const liveProxies = currentAiProxySnapshot();
  const matchingProxies = liveProxies?.profileId === active.profile.id &&
    liveProxies.revisionId === active.profile.activeRevisionId &&
    liveProxies.modeRevision === store.manualOutbound?.revision ? liveProxies : null;
  const proxyMap = (matchingProxies?.proxies ?? {}) as ProxyMap;
  const runtimeGroup = store.runtime?.phase === "running" && active.profile.routingMode === "rule" && store.manualOutbound?.mode === "ai"
    ? proxyMap[OPENAI_GROUP_NAME] : undefined;
  const ranking = policy.benchmarkVersion >= 2;
  const rankingSnapshot = runtimeGroup ? matchingProxies?.openaiRanking as RouteSnapshot["stability"] | undefined : undefined;
  const recommendations = openAiRecommendations(active.profile, rankingSnapshot, runtimeGroup?.all);
  const candidates = ranking ? recommendations.map(node => node.name) : policy.selectedNodes.map(node => node.name).filter(name => runtimeGroup?.all?.includes(name));
  const pickerBusy = Boolean(pending) || Boolean(running && task?.phase === "applying");
  const recovery = policy.enabled ? aiRecoveryMarkup(runtimeGroup,
    candidates.some(n => runtimeGroup?.all?.includes(n) && aiNodeBlockReason(proxyMap[n]) === null),
    pickerBusy, pending?.group === OPENAI_GROUP_NAME && pending.node === null) : "";
  const currentNode = runtimeGroup?.now ?? (ranking ? recommendations.find(node => node.rank !== null)?.name : policy.selectedNodes[0]?.name) ?? "—";
  const progress = task?.total
    ? Math.min(100, Math.round((task.completed / task.total) * 100))
    : running
      ? 6
      : 0;
  const statusText = running
    ? `${openAiTaskPhaseLabel(task!)} · ${task!.completed}/${task!.total || "—"}`
    : anotherTaskRunning
      ? `${runningProfileName} 正在生成 OpenAI 容灾`
    : policy.enabled
      ? `${policy.selectedNodes.length} 个候选节点${policy.selectedNodes.length === 1 ? " · 暂无备用" : ""} · ${policy.healthyCount}/${policy.candidateCount} 个候选通过`
      : "尚未创建托管策略";
  const markup = `
    <div class="openai-policy-head" data-render-key="policy-head">
      <div class="openai-policy-title">
        <span class="openai-mark">AI</span>
        <div>
          <div class="openai-title-line"><h3><!--i18n:ui-7a4d4aceddd19e-->OpenAI 自动灾备</h3><span class="managed-badge"><!--i18n:ui-3360178d20462b-->托管策略</span></div>
          <p>${escapeHtml(statusText)}</p>
        </div>
      </div>
      <div class="openai-policy-actions">
        ${running
          ? "<button class=\"button button-danger\" data-render-key=\"policy-generation\" data-openai-action=\"cancel\"><!--i18n:ui-605fca0de84789-->停止检测</button>"
          : `<button class="button button-primary" data-render-key="policy-generation" data-openai-action="generate" ${anotherTaskRunning ? "disabled" : ""}>${anotherTaskRunning ? "其他订阅生成中" : policy.enabled ? "重新筛选节点" : "生成 AI 策略"}</button>`}
        <button type="button" class="button button-quiet" data-render-key="policy-health" data-openai-action="health" ${nodeSelectionButtonAttributes(healthLoading, !health.enabled || health.pending || health.running)}>${health.cancelling ? "正在取消检查…" : health.starting ? "正在启动检查…" : health.running ? "健康检查中…" : "立即健康检查"}</button>
        <button class="button button-quiet" data-render-key="policy-details" data-openai-action="details" ${!policy.enabled || store.runtime?.phase !== "running" ? "disabled" : ""}><!--i18n:ui-396fc72d71dc09-->节点详情</button>
        ${policy.enabled && !task?.running ? "<button class=\"button button-danger\" data-render-key=\"policy-disable\" data-openai-action=\"disable\"><!--i18n:ui-4e6fd0e28c5586-->停用</button>" : ""}
      </div>
    </div>
    ${recovery}
    ${ranking && policy.enabled ? '<p class="hint" data-render-key="ai-screen-rule"><!--i18n:ui-ai-screen-rule-->完整筛选后，自动模式使用排名第一的合格节点；手动固定的选择保持不变。</p>' : ""}
    ${running ? `
      <div class="openai-progress" aria-label="${escapeHtml(task!.message)}">
        <span style="width:${progress}%"></span>
      </div>
      <p class="openai-progress-copy">${escapeHtml(task!.message)}</p>
    ` : ""}
    <p class="hint"><!--i18n:ui-98fb0351f362e3-->至少 1 个合格节点即可使用，最多保留 10 个优选节点。单节点时无备用出口，2 个及以上支持自动故障切换。</p>
    ${aiHealthMarkup(health, resultsOpen)}
    ${taskForActive && task?.diagnostics ? `<p class="hint openai-selection-report"><!--i18n:ui-057cee97334cd9-->可提取 ${task.diagnostics.extracted} · 地区排除 ${task.diagnostics.excludedRegion} · 成本排除 ${task.diagnostics.excludedCost} · 符合条件 ${task.diagnostics.eligible} · 本轮检测 ${task.diagnostics.tested} · 初检通过 ${task.diagnostics.reachable ?? '待检测'} · 质量通过 ${task.diagnostics.qualityPassed ?? '待检测'} · 入选 ${task.diagnostics.selected ?? '待确定'}</p>` : ''}
    ${active.profile.routingMode !== "rule" ? "<p class=\"warning-box\"><!--i18n:ui-55972c6ea8e538-->当前为全局或直连模式，AI 专用分流规则暂不参与。需要 AI 分流时，请先在「自选节点」选择规则模式，再切回 AI 代理。</p>" : ""}
    ${taskForActive && task?.phase === "failed" && task.error ? `<div class="openai-error">${escapeHtml(task.error)}</div>` : ""}
    ${rankingSnapshot?.profileId === active.profile.id && rankingSnapshot.revisionId === active.profile.activeRevisionId && rankingSnapshot.running && rankingSnapshot.commonFailure ? "<p class=\"hint\"><!--i18n:ui-aa92a6c69d426d-->多个出口同时探测失败，等待复查。</p>" : ""}
    ${ranking ? openAiRecommendationMarkup(recommendations, runtimeGroup?.now, runtimeGroup ? proxyMap : undefined) : policy.enabled ? "<p class=\"hint\"><!--i18n:ui-4233f2dfd46209-->重新筛选节点后可查看推荐顺序。</p>" : ""}
    ${runtimeGroup && policy.enabled ? nodeSelectionMarkup(OPENAI_GROUP_NAME, runtimeGroup, pickerBusy, candidates, proxyMap, recommendations, {
      draft: aiNodeDraft?.node, pending: pending?.group === OPENAI_GROUP_NAME ? pending : undefined,
    }) : "<p class=\"node-choice-help\"><!--i18n:ui-d3bc2ee2fcc02d-->生成灾备并启动核心后，可手动选择候选节点。不需要 OpenAI 灾备时，请在「自选节点」页切换为普通策略组选点。</p>"}
    <div class="openai-policy-stats">
      <div><span>${runtimeGroup?.now ? "当前节点" : "候选首选"}</span><strong>${escapeHtml(currentNode)}</strong></div>
      <div><span><!--i18n:ui-c9a310c6e49920-->自动维护</span><strong>${policy.autoMaintain ? "订阅更新后执行" : "仅手动执行"}</strong></div>
      <div><span><!--i18n:ui-8e7d9d3679ab43-->上次筛选</span><strong>${formatPolicyDate(policy.lastBenchmarkedAt)}</strong></div>
      <div><span><!--i18n:ui-3761bcb9b0074c-->故障策略</span><strong>${runtimeGroup?.manualNode ? "手动固定 · 暂停自动切换" : runtimeGroup?.fixed ? "手动优先 · 失效后由核心回退" : policy.selectedNodes.length === 1 ? "单节点 · 暂无备用" : ranking ? "按推荐顺序接替 · 健康节点保持" : "基础 Fallback · 可能自动回切"}</strong></div>
    </div>
    <p class="hint"><!--i18n:ui-630730e4bb05d1-->${ranking ? "评分权重为模型流完成率 45%、连通性 25%、流量倍率 20%、延迟与波动 10%。缺少可归因的模型流样本时，按现有证据暂定推荐。" : "基础探测仅验证接口可达。"} AI 自动选点通过当前订阅的规则模式生效。切换只影响后续命中此组的新连接，不会断开已有会话。域名路由或本地规则可能优先。</p>
  `;
  // Patch stable controls without disturbing focus or a deliberately chosen draft.
  if (openAiPolicyMarkup === markup) return;
  stableMarkup(container, markup);
  openAiPolicyMarkup = markup;
  const select = container.querySelector<HTMLSelectElement>('form[data-node-group] select');
  const intended = select ? Array.from(select.options).find(option => option.defaultSelected)?.value : undefined;
  if (select && intended !== undefined && select.value !== intended) select.value = intended;
}

async function startOpenAiGeneration(profileId?: string) {
  if (store.manualOutbound?.mode !== "ai") {
    navigate("proxies"); toast("请先点击「使用 AI 代理」确认切换，再生成灾备策略。", "info"); return;
  }
  const targetProfileId = profileId ?? store.activeProfile?.profile.id;
  if (!targetProfileId) {
    toast("请选择需要生成 OpenAI 容灾的订阅", "error");
    return;
  }
  const profile = store.subscriptions.find(
    (subscription) => subscription.profile.id === targetProfileId,
  )?.profile ?? (store.activeProfile?.profile.id === targetProfileId
    ? store.activeProfile.profile
    : null);
  const task = await action(
    `${profile?.displayName ?? "订阅"}：OpenAI 容灾生成已启动`,
    () => api.startOpenAiPolicyGeneration(targetProfileId, true),
  );
  if (!task) return;
  store.openAiTask = task;
  renderOpenAiPolicy();
  renderSubscriptions();
}

async function cancelOpenAiGeneration() {
  const task = await action("正在停止检测", () => api.cancelOpenAiPolicyGeneration());
  if (!task) return;
  store.openAiTask = task;
  renderOpenAiPolicy();
  renderSubscriptions();
}

function refreshOpenAiTask() {
  return pageReads.run('ai-task', dataContext(), performOpenAiTaskRead);
}
async function performOpenAiTaskRead() {
  const previous = store.openAiTask;
  const task = await action("", () => api.openAiPolicyTask());
  if (!task) return;
  store.openAiTask = task;
  renderOpenAiPolicy();
  renderSubscriptions();
  if (
    previous?.running &&
    !task.running &&
    task.finishedAt &&
    task.finishedAt !== openAiTaskFinishedAt
  ) {
    openAiTaskFinishedAt = task.finishedAt;
    if (task.phase === "completed") {
      const outletText = task.outlet && ({
        confirmed: "已核对本轮推荐出口", manual: "已保留手动固定的节点", saved: "筛选结果已保存",
        waiting: "等待可用节点", unverified: "实际出口待核对",
      } as const)[task.outlet];
      const profileName = store.subscriptions.find(s => s.profile.id === task.profileId)?.profile.displayName ?? "";
      const detail = localizeText(task.message);
      const summary = outletText ? message("ui-ai-screen-result", { name: profileName, detail, outlet: localizeText(outletText) }) : null;
      toast(
        summary ?? task.message, task.outlet === "unverified" || task.outlet === "waiting" ? "info" : "success",
      );
      await refreshBase();
      if (store.runtime?.phase === "running" && task.profileId === store.activeProfile?.profile.id) {
        await Promise.all([refreshProxies(), refreshRules()]);
      }
    } else if (task.phase === "failed") {
      toast(task.error ?? task.message, "error");
    } else if (task.phase === "cancelled") {
      toast("OpenAI 节点筛选已停止", "info");
    }
  }
}

function refreshProxies(quiet = false) {
  const contextKey = () => `${proxySelectionReadRevision}/${pageContext()}`;
  const context = contextKey();
  return pageReads.run('proxies', context, async () => {
    if (context !== contextKey()) return;
    await performProxyRead(quiet, context, contextKey);
  });
}
async function performProxyRead(quiet: boolean, context: string, contextKey = pageContext) {
  const profile = store.activeProfile?.profile;
  const sequence = ++proxyReadSequence;
  const runtimeRevision = runtimeMutationRevision;
  const runtimeIdentity = runningProxyIdentity();
  const contextCurrent = () => context === contextKey() && sequence === proxyReadSequence && runtimeRevision === runtimeMutationRevision && runningProxyIdentity() === runtimeIdentity
    && profile?.id === store.activeProfile?.profile.id && profile?.activeRevisionId === store.activeProfile?.profile.activeRevisionId;
  if (store.runtime?.phase !== "running" || !profile) {
    store.proxies = null;
    overviewNodeDetails = {};
    renderProxies();
    renderOverviewNodes();
    return;
  }
  let received = false;
  try {
    const result = await api.proxies();
    received = true;
    if (!contextCurrent() || store.runtime?.phase !== "running") return;
    if (result.modeRevision !== store.manualOutbound?.revision) throw new Error("选点方式已变化，请刷新页面状态后重试");
    if (result.profileId !== profile.id || result.revisionId !== profile.activeRevisionId) throw new Error("节点信息与当前配置不一致，请刷新重试");
    store.proxies = result;
    store.proxySnapshotRuntime = runtimeIdentity;
    proxyReadError = "";
    renderProxies();
    renderOverviewNodes();
    if (store.view !== "overview") return;
    const map = (result.proxies ?? {}) as ProxyMap;
    const groups = generalGroups(map, profile.routingMode);
    const general = groups.includes(overviewGroup) ? overviewGroup : groups[0];
    const targets = [general, profile.routingMode === "rule" && store.manualOutbound?.mode === "ai" && profile.openaiPolicy.enabled && map[OPENAI_GROUP_NAME] ? OPENAI_GROUP_NAME : null].filter((value): value is string => Boolean(value));
    const details = await Promise.all(targets.map(async group => {
      try { return [group, await api.currentNodeDetails(group)] as const; }
      catch { return [group, undefined] as const; }
    }));
    if (!contextCurrent() || store.runtime?.phase !== "running") return;
    overviewNodeDetails = Object.fromEntries(details.filter((entry): entry is readonly [string, CurrentNodeDetails] => Boolean(entry[1])));
    renderOverviewNodes();
  } catch (error) {
    if (!contextCurrent()) return;
    proxyReadError = errorMessage(error);
    // A transient background list error must not erase a freshly verified
    // exit. A received reply with a mismatched identity is never retained.
    if (!received && quiet && store.proxies?.profileId === profile.id &&
        store.proxies?.revisionId === profile.activeRevisionId && store.proxies?.modeRevision === store.manualOutbound?.revision) return;
    store.proxies = null;
    overviewNodeDetails = {};
    renderProxies();
    renderOverviewNodes();
    if (!quiet) toast(proxyReadError, "error");
  }
}

function renderOverviewNodes() {
  if (!['overview'].includes(store.view)) return;
  const container = $("#overview-nodes-content");
  if (!container) return;
  const profile = store.activeProfile?.profile;
  if (overviewProfile !== profile?.id) { overviewProfile = profile?.id ?? ""; overviewGroup = ""; overviewNodeDetails = {}; }
  const running = store.runtime?.phase === "running";
  if (overviewExtension) {
    const current = currentAiProxySnapshot();
    const verified = current && profile && current.profileId === profile.id &&
      current.revisionId === profile.activeRevisionId && current.modeRevision === store.manualOutbound?.revision;
    overviewExtension.usage(profile && store.subscriptions.find(s => s.profile.id === profile.id), profile);
    overviewExtension.nodes(profile, verified ? (current.proxies ?? {}) as ProxyMap : null, overviewGroup, overviewNodeDetails);
  }
  if (!running || !profile || !store.proxies || profile.routingMode === "direct") {
    container.innerHTML = `<p class="node-choice-help"><!--i18n:-->${escapeHtml(!running ? "核心未运行，没有当前生效的代理节点。" : !profile ? "请先选用配置。" : profile.routingMode === "direct" ? "当前为直连模式，不使用代理节点。切回规则或全局模式后可选点。" : proxyReadError || "正在读取节点信息…")}</p>`;
    return;
  }
  const map = (store.proxies.proxies ?? {}) as ProxyMap;
  const groups = generalGroups(map, profile.routingMode);
  if (!groups.includes(overviewGroup)) overviewGroup = groups[0] ?? "";
  const html = `${groups.length > 1 ? `<label class="overview-node-selector"><!--i18n:ui-324f578cb63b92-->查看普通策略组（仅切换展示）<select id="overview-node-group">${groups.map(name => `<option value="${escapeHtml(name)}" ${overviewGroup === name ? "selected" : ""}>${escapeHtml(name)}</option>`).join("")}</select></label>` : ""}
    <div class="overview-node-grid">${overviewGroup ? currentNodeMarkup(profile.routingMode === "global" ? "全局代理" : "普通代理", overviewGroup, map, overviewNodeDetails[overviewGroup]) : "<p class=\"node-choice-help\"><!--i18n:ui-20e27f9c31c25f-->当前配置没有可展示的普通代理组，请在「配置」检查节点与分流规则。</p>"}
    ${profile.routingMode === "rule" && store.manualOutbound?.mode === "ai" && profile.openaiPolicy.enabled && map[OPENAI_GROUP_NAME] ? currentNodeMarkup("OpenAI 专用出口", OPENAI_GROUP_NAME, map, overviewNodeDetails[OPENAI_GROUP_NAME]) : ""}</div>
    <p class="node-choice-help"><!--i18n:ui-43f2a91421a7e9-->${profile.routingMode === "global" ? "全局模式按 GLOBAL 组路由，不使用 OpenAI 专用分流规则。" : store.manualOutbound?.mode === "ai" && profile.openaiPolicy.enabled ? "OpenAI 专用出口仅用于命中对应规则的请求；用户自定义规则可能优先。" : "OpenAI 灾备未启用，普通代理选点可独立使用。"} 切换只影响后续新连接，不主动断开已有连接。</p>`;
  stableMarkup(container, html);
}

async function changeNode(group: string, node: string | null, returnFocus?: HTMLElement) {
  const profile = store.activeProfile?.profile;
  const mode = store.manualOutbound;
  const ai = group === OPENAI_GROUP_NAME;
  const snapshot = ai ? currentAiProxySnapshot() : store.proxies;
  if (nodeSelectionBusy) {
    if (nodeSelectionPending && nodeSelectionPending.context !== nodeSelectionContext())
      toast("上一项节点操作尚未结束，请稍后重试", "info");
    return;
  }
  const eligible = () => !runtimeActionInFlight && !networkModeSwitching && !manualModeSwitching &&
    !settingsSaving && !(ai && store.openAiTask?.profileId === profile?.id && store.openAiTask?.running && store.openAiTask.phase === "applying");
  if (!profile?.activeRevisionId || store.runtime?.phase !== "running" || !snapshot || !mode || !eligible() ||
      (ai ? mode.mode !== "ai" || profile.routingMode !== "rule" : mode.mode !== "manual") ||
      snapshot.profileId !== profile.id || snapshot.revisionId !== profile.activeRevisionId || snapshot.modeRevision !== mode.revision) {
    toast("节点状态尚未就绪，请刷新后重试", "info");
    return;
  }
  const map = (snapshot.proxies ?? {}) as ProxyMap;
  if (node !== null && !map[group]?.all?.includes(node)) {
    toast("节点已不在当前策略组，请刷新后重新选择", "info");
    return;
  }
  const blocked = ai && node !== null ? aiNodeBlockReason(map[node]) : null;
  if (blocked) { toast(blocked, "info"); return; }
  const alreadyApplied = () => {
    if (!ai) return false;
    const live = currentAiProxySnapshot();
    return live?.profileId === profile.id && live.revisionId === profile.activeRevisionId &&
      live.modeRevision === mode.revision && isConfirmedAiChoice(group, (live.proxies as ProxyMap | undefined)?.[group], node);
  };
  if (alreadyApplied()) return;

  const context = nodeSelectionContext();
  const current = () => context === nodeSelectionContext();
  let reconcile = false;
  nodeSelectionBusy = true;
  try {
    if (!ai || (node === null && !pausedManualNode(map[group]))) {
      const confirmed = await confirmAction({ title: node === null ? "恢复自动选择？" : "应用所选节点？", message: `${group}${node === null ? "：恢复该组的自动策略。" : ` → ${node}。`}只影响命中此组的后续新连接，不主动断开已有连接。Fallback / URLTest 的手动选择为优先使用，失效时核心仍可能回退。`, confirmLabel: node === null ? "恢复自动" : "应用节点", returnFocus });
      if (!confirmed) return;
    } else if (node !== null && map[node]?.trafficMultiplier == null) {
      const confirmed = await confirmAction({ title: "确认节点费用", message: "此节点的流量倍率未知，仍要应用吗？已有连接不会断开。", confirmLabel: "应用节点", returnFocus });
      if (!confirmed) return;
    }
    if (!current() || !eligible() || (ai && !currentAiProxySnapshot())) {
      toast("配置或运行状态已变化，请重新选择", "error");
      return;
    }
    if (alreadyApplied()) return;

    nodeSelectionPending = { context, group, node, phase: "write" };
    proxySelectionReadRevision++;
    proxyReadSequence++;
    renderProxies();
    let receipt;
    try {
      receipt = node === null
        ? await api.clearProxySelection(group, profile.id, profile.activeRevisionId, mode.revision)
        : await api.selectProxy(group, node, profile.id, profile.activeRevisionId, mode.revision);
    } catch (error) {
      if (current()) toast(errorMessage(error), "error");
      return;
    }
    if (!current()) return;

    // Supersede list reads started while the write was pending. The receipt
    // itself is the evidence; even a stalled full list cannot delay this UI.
    proxySelectionReadRevision++;
    proxyReadSequence++;
    reconcile = true;
    const observed = receipt?.group === group && Boolean(receipt.groupType);
    if (observed) {
      const latest = store.proxies ?? snapshot;
      const proxies = (latest.proxies ?? {}) as ProxyMap;
      const groupView = {
        ...proxies[group],
        type: receipt.groupType ?? proxies[group]?.type,
        now: receipt.now ?? undefined,
        fixed: receipt.fixed ?? undefined,
        // Match the full-list projection: only managed Selector exposes a
        // persisted manual choice as "auto switching paused".
        manualNode: receipt.groupType === "Selector" ? receipt.manualNode : undefined,
        // An ambiguous write can expose the actual exit without confirming the
        // operation. A fresh, scoped full list can replace this local projection.
        aiChoiceUnverified: ai && receipt.writeState !== "accepted",
      };
      store.proxies = { ...latest, proxies: { ...proxies, [group]: groupView } };
      delete overviewNodeDetails[group];
    }
    if (receipt?.group !== group || receipt.writeState !== "accepted") {
      toast(observed && receipt.now ? `节点操作结果未确认，核心当前出口：${receipt.now}。请刷新核对。` : "节点操作结果未确认，请刷新核对。", "info");
    } else if (observed && node !== null && receipt.now === node &&
        (receipt.groupType === "Selector" ? !ai || receipt.manualNode === node : receipt.fixed === node)) {
      if (ai) aiNodeDraft = null;
      toast(`已应用节点：${node}`, "success");
    } else if (observed && node === null &&
        (receipt.groupType === "Selector" && ai ? receipt.manualNode === null : !receipt.fixed)) {
      if (ai) aiNodeDraft = null;
      const waiting = ai && receipt.groupType === "Selector" && receipt.now === "REJECT";
      toast(waiting ? "自动选点已开启，正在等待可用节点。" : "已恢复自动选择", waiting ? "info" : "success");
    } else if (observed && node !== null && receipt.now && receipt.now !== node) {
      toast(receipt.fixed === node ? `已设为优先节点，当前出口：${receipt.now}` : `核心仍使用 ${receipt.now}，尚未切到所选节点。`, "info");
    } else {
      toast("节点操作已提交，但暂未核实实际出口，请刷新后查看。", "info");
    }
  } finally {
    nodeSelectionPending = null;
    nodeSelectionBusy = false;
    renderProxies();
    renderOverviewNodes();
    if (reconcile) void refreshProxies(true);
  }
}

function renderProxies() {
  renderOpenAiPolicy();
  if (store.view !== "manual") return;
  const container = $("#proxy-groups")!;
  const pending = currentNodeSelection();
  const map = (store.runtime?.phase === "running" ? store.proxies?.proxies ?? {} : {}) as ProxyMap;
  const mode = store.activeProfile?.profile.routingMode ?? "rule";
  const groups = generalGroups(map, mode);
  if (!groups.length) {
    container.className = "card-list empty-state";
    setLocalizedText(container, !store.activeProfile ? "还没有选用配置。请添加订阅或导入本地 YAML 后选用。" : mode === "direct" ? "直连模式不使用代理节点，切回规则或全局模式后选择。" : proxyReadError || "启动核心后查看订阅策略组及提供器节点。");
    return;
  }
  const open = new Set(Array.from(container.querySelectorAll<HTMLDetailsElement>('details[open]')).map(el => el.dataset.group));
  const firstRender = !Array.from(container.querySelectorAll<HTMLDetailsElement>('details')).some(el => groups.includes(el.dataset.group ?? ""));
  const query = ($("#manual-search") as HTMLInputElement).value;
  const sort = ($("#manual-sort") as HTMLSelectElement).value;
  const listKey = [store.activeProfile?.profile.id, store.activeProfile?.profile.activeRevisionId, query, sort].join('/');
  if (listKey !== nodeListKey) { nodeListKey = listKey; nodeLimits.clear(); }
  const busy = store.manualOutbound?.mode !== "manual" || manualModeSwitching;
  const testResults = nodeTests.results();
  const batchTesting = nodeTests.busy() || !nodeTestContext();
  const singleTests = nodeTests.pendingSingles();
  container.className = "card-list manual-groups";
  stableMarkup(container, groups.map((name, index) => {
    const value = map[name];
    const autoPending = pending?.group === name && pending.node === null;
    return `<details class="proxy-card manual-group" data-render-key="${escapeHtml(name)}" data-group="${escapeHtml(name)}" ${open.has(name) || firstRender && index === 0 || query ? 'open' : ''}>
      <summary><strong>${escapeHtml(name)}</strong><span><!--i18n:ui-d40d81d38c61ec-->${escapeHtml(value.now ?? '按组策略')} · ${value.all?.length ?? 0} 节点</span><small>${escapeHtml(value.type ?? '')}</small></summary>
      <div class="manual-group-actions"><button class="button button-quiet proxy-details" data-group="${escapeHtml(name)}"><!--i18n:ui-a036d77c0a31b5-->当前出口详情</button>${autoPending || value.fixed && ['Fallback','URLTest'].includes(value.type ?? '') ? `<button class="button button-quiet" data-render-key="manual-restore-auto" data-node-auto="${escapeHtml(name)}" ${nodeSelectionButtonAttributes(autoPending, busy || Boolean(pending))}>${autoPending ? pending.phase === 'verify' ? '正在核实出口…' : '正在恢复…' : '恢复自动'}</button>` : ''}</div>
      ${open.has(name) || firstRender && index === 0 || query ? nodeGridMarkup(name, map, query, sort, busy, testResults, batchTesting, nodeLimits.get(name) ?? 200, singleTests, pending) : ""}</details>`;
  }).join(''));
}

function showCurrentAiNode() {
  const profile = store.activeProfile?.profile;
  if (store.manualOutbound?.mode !== "ai" || profile?.routingMode !== "rule" || !profile.openaiPolicy.enabled) {
    toast("当前未启用规则模式下的 AI 策略组", "info");
    return;
  }
  void openNodeDetails(OPENAI_GROUP_NAME);
}

function renderNodeDetails() {
  const details = store.nodeDetails;
  const container = $("#node-details-content");
  if (!container || !details) return;
  const history = details.history.filter((sample) => sample.delayMs > 0).slice(-5);
  const delays = history.map((sample) => sample.delayMs);
  const minDelay = delays.length ? Math.min(...delays) : 0;
  const maxDelay = delays.length ? Math.max(...delays) : 0;
  const bars = history.length
    ? history
        .map((sample, index) => {
          const ratio = maxDelay === minDelay
            ? 0.5
            : (sample.delayMs - minDelay) / (maxDelay - minDelay);
          return `<span title="${sample.delayMs} ms" style="height:${Math.round(18 + ratio * 16)}px;opacity:${0.65 + index * 0.07}"></span>`;
        })
        .join("")
    : "<em><!--i18n:ui-c84999752d52e9-->暂无历史</em>";
  const average = delays.length
    ? Math.round(delays.reduce((sum, delay) => sum + delay, 0) / delays.length)
    : null;
  const latestTime = history[history.length - 1]?.time;
  const detailsRows = [
    ["节点名称", details.nodeName],
    ["传输网络", details.network?.toUpperCase() ?? "未声明"],
    ["服务器", details.maskedServer ?? "由 Provider 托管"],
    ["TLS", details.tls ?? "未声明"],
    ["端口", details.port ?? "—"],
    ["UDP", details.udp == null ? "未知" : details.udp ? "支持" : "关闭"],
    ["Provider", details.providerName ?? "本地配置"],
    ["探测状态", details.alive == null ? "尚未验证" : details.alive ? "最近探测可达" : "最近探测失败"],
  ];
  container.innerHTML = `
    <header class="node-modal-header">
      <div class="node-modal-identity"><span class="node-modal-mark">${escapeHtml(Array.from(details.nodeName).slice(0, 2).join("").toUpperCase())}</span><div><h2 id="node-details-title"><!--i18n:ui-99b4dab29fa187-->当前节点信息</h2><p><!--i18n:ui-6a9e4e0846e84b-->${escapeHtml(details.group)} · 当前生效链路</p></div></div>
      <button class="button button-quiet" data-node-modal-action="close"><!--i18n:ui-3fd47edce45b36-->关闭</button>
    </header>
    <div class="node-health-summary">
      <div><span><!--i18n:ui-6320b4a8722a85-->状态</span><strong>${details.alive == null ? "尚未验证" : details.alive ? "最近探测可达" : "最近探测失败"}</strong></div>
      <div><span><!--i18n:ui-18045b8c40f135-->延迟</span><strong>${details.lastDelayMs == null ? "—" : `${details.lastDelayMs} ms`}</strong></div>
      <div><span><!--i18n:ui-ab2f31f30acf7f-->协议</span><strong>${escapeHtml(details.nodeType)} · ${escapeHtml(details.tls ?? "无 TLS")}</strong></div>
      <div><span><!--i18n:ui-85c449ce83ea6f-->最近检测</span><strong>${latestTime ? formatPolicyDate(latestTime) : "暂无"}</strong></div>
    </div>
    <section class="node-route-card"><span><!--i18n:ui-8664449facaf0e-->当前代理链路</span><strong>${details.routeChain.map(escapeHtml).join(" <i>›</i> ")}</strong></section>
    <div class="node-detail-grid">
      ${detailsRows.map(([label, value]) => `<div><span>${escapeHtml(label)}</span><strong>${escapeHtml(value)}</strong></div>`).join("")}
    </div>
    <section class="node-history-card">
      <div><strong><!--i18n:ui-e668998bbd035b-->最近 ${history.length || 0} 次检测</strong><span>${average == null ? "暂无有效延迟记录" : `平均 ${average} ms · ${details.alive === false ? "等待故障切换" : "未触发切换"}`}</span></div>
      <div class="node-latency-bars">${bars}</div>
    </section>
    <footer class="node-modal-footer">
      <span><!--i18n:ui-d31593cca4ed0e-->敏感凭据已隐藏，仅展示诊断所需信息</span>
      <div class="toolbar">
        <button class="button button-quiet" data-node-modal-action="retest"><!--i18n:ui-0c755e7bd771d3-->重新测速</button>
        <button class="button button-primary" data-node-modal-action="switch"><!--i18n:ui-2b5d61e80433a8-->切换节点</button>
      </div>
    </footer>`;
}

async function openNodeDetails(group: string | null) {
  if (!group) {
    toast("当前没有可展示的代理组", "info");
    return;
  }
  if (store.runtime?.phase !== "running") {
    toast("请先启动 Mihomo，再读取当前节点信息", "info");
    return;
  }
  const context = nodeDetailsContext(group);
  const ticket = nodeDetailsSession.begin(context);
  if (ticket === null) return;
  nodeDetailsGroup = group;
  nodeDetailsReturnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  let details: CurrentNodeDetails;
  try { details = await api.currentNodeDetails(group); }
  catch (error) {
    if (nodeDetailsSession.accepts(ticket, nodeDetailsContext(group))) { closeNodeDetails(); toast(errorMessage(error), "error"); }
    return;
  } finally { nodeDetailsSession.settle(ticket); }
  if (!nodeDetailsSession.accepts(ticket, nodeDetailsContext(group))) return;
  store.nodeDetails = details;
  renderNodeDetails();
  $("#node-details-modal")!.classList.remove("is-hidden");
  $("#node-details-modal")!.setAttribute("aria-hidden", "false");
  syncModalScrollLock();
  const close = $("#node-details-modal [data-node-modal-action='close']") as HTMLButtonElement;
  close?.focus();
}

function closeNodeDetails() {
  nodeDetailsSession.close();
  nodeDetailsGroup = null;
  store.nodeDetails = null;
  $("#node-details-modal")?.classList.add("is-hidden");
  $("#node-details-modal")?.setAttribute("aria-hidden", "true");
  syncModalScrollLock();
  if (nodeDetailsReturnFocus?.isConnected) nodeDetailsReturnFocus.focus({ preventScroll: true });
  nodeDetailsReturnFocus = null;
}

function focusNodeGroup(group: string) {
  closeNodeDetails();
  navigate(group === OPENAI_GROUP_NAME ? "proxies" : "manual");
  renderProxies();
  const card = group === OPENAI_GROUP_NAME ? $("#openai-policy-card") : $$(".proxy-card").find((element) => element.dataset.group === group);
  if (card?.tagName === "DETAILS") (card as HTMLDetailsElement).open = true;
  card?.scrollIntoView({ behavior: "smooth", block: "center" });
  (card?.querySelector("select, button") as HTMLElement | null)?.focus();
}

function refreshRules() {
  return pageRead('rules', '#rules-refresh', async current => {
    const result = await api.rules();
    if (!current()) return;
    store.rules = result;
    renderRules();
  });
}

function renderRules() {
  if (store.view !== "rules") return;
  const query = ($("#rule-search") as HTMLInputElement)?.value.toLowerCase() ?? "";
  const rules = ((store.rules?.rules ?? []) as any[]).filter((rule) =>
    !query || JSON.stringify(rule).toLowerCase().includes(query),
  );
  $("#rules-body")!.innerHTML =
    rules.slice(0, ruleDisplayLimit)
      .map(
        (rule) => `<tr><td>${escapeHtml(rule.type)}</td><td>${escapeHtml(rule.payload)}</td><td>${escapeHtml(rule.proxy)}</td></tr>`,
      )
      .join("") || "<tr><td colspan=\"3\"><!--i18n:ui-ae8dd3b2073b39-->没有匹配规则</td></tr>";
  $("#rules-more")!.hidden = rules.length <= ruleDisplayLimit;
  setLocalizedText($("#rules-more")!, `显示更多（${Math.min(ruleDisplayLimit, rules.length)}/${rules.length}）`);
}

function refreshConnections() {
  return pageRead('connections', '#connections-refresh', async current => {
    const result = await api.connections();
    if (!current()) return;
    store.connections = result;
    renderConnections();
  });
}

function renderConnections() {
  if (store.view !== "connections") return;
  const payload = store.connections ?? {};
  const connections = (payload.connections ?? []) as any[];
  $("#connection-totals")!.innerHTML = `<span><!--i18n:ui-9e07e3c0532d49-->上传 <strong>${formatBytes(payload.uploadTotal)}</strong></span><span><!--i18n:ui-4673a230616561-->下载 <strong>${formatBytes(payload.downloadTotal)}</strong></span><span><!--i18n:ui-a5574109f0208e-->连接 <strong>${connections.length}</strong></span>`;
  stableMarkup($("#connections-body")!,
    connections.slice(0, connectionDisplayLimit)
      .map((connection) => {
        const metadata = connection.metadata ?? {};
        const target = metadata.host || metadata.destinationIP || "—";
        const chains = Array.isArray(connection.chains) ? connection.chains.join(" → ") : "—";
        return `
          <tr data-render-key="${escapeHtml(connection.id)}">
            <td><strong>${escapeHtml(target)}</strong><small>:${escapeHtml(metadata.destinationPort)}</small></td>
            <td>${escapeHtml(metadata.network ?? metadata.type)}</td>
            <td>${escapeHtml(connection.rule)} ${escapeHtml(connection.rulePayload)}</td>
            <td>${escapeHtml(chains)}</td>
            <td>↑ ${formatBytes(connection.upload)}<br>↓ ${formatBytes(connection.download)}</td>
            <td><button class="button button-danger close-connection" data-connection-id="${escapeHtml(connection.id)}" ${closingConnections.has(connection.id) ? 'disabled' : ''}>${closingConnections.has(connection.id) ? '正在关闭…' : '关闭'}</button></td>
          </tr>
        `;
      })
      .join("") || "<tr><td colspan=\"6\"><!--i18n:ui-dec4a91cf484af-->暂无活动连接</td></tr>");
  $("#connections-more")!.hidden = connections.length <= connectionDisplayLimit;
  setLocalizedText($("#connections-more")!, `显示更多（${Math.min(connectionDisplayLimit, connections.length)}/${connections.length}）`);
}

async function refreshLogs() {
  await logsView.refresh();
}

function runDiagnostics() {
  return diagnosticsView.run();
}
const diagnosticsView = createDiagnostics({
  ...api, context: () => JSON.stringify([pageContext(), store.runtime?.startedAt, store.settings?.networkMode,
    store.settings?.mixedPort, store.settings?.controllerPort, store.activeProfile?.profile.routingMode, appLifecycle.generation]),
  allowed: () => store.view === 'diagnostics' && !appLifecycle.paused,
  networkMode: () => store.settings?.networkMode,
  error: errorMessage,
  changed: snapshot => {
    stableMarkup($("#diagnostic-list")!, diagnosticRowsMarkup(snapshot));
    $("#diagnostic-list")!.setAttribute('aria-busy', String(snapshot.phase === 'running'));
    setLocalizedText($("#diagnostic-status")!, snapshot.message);
    const button = $("#run-diagnostics") as HTMLButtonElement;
    button.disabled = snapshot.pending;
    setLocalizedText(button, snapshot.pending ? snapshot.phase === 'interrupted' ? '正在结束…' : '正在诊断…' : snapshot.phase === 'idle' ? '立即诊断' : '重新诊断');
    button.setAttribute('aria-busy', String(snapshot.pending));
  },
});

const logsView = mountLogs($("#logs-view")!, { api, confirm: confirmAction, visible: () => store.view === "logs" });
const openAiCosts = mountOpenAiCosts({
  profile: () => store.activeProfile ? { id: store.activeProfile.profile.id, revision: store.activeProfile.profile.activeRevisionId } : null,
  read: api.openAiCosts, save: api.saveOpenAiCosts,
  confirm: message => confirmAction({ title: "节点成本策略", message, confirmLabel: "确认", returnFocus: $("#openai-cost-settings summary") ?? undefined }),
  changed: () => { void refreshProxies(true); },
});
const subscriptionEditor = mountSubscriptionEditor($("#subscription-manager-list")!, {read: api.readSubscriptionEdit, save: api.saveSubscriptionEdit, changed: refreshBase, error: errorMessage});
const localRouting = mountDomainRouting($("#routing-view")!, {
  api, confirm: confirmAction, error: errorMessage,
  globalToggle: $("#global-domain-route") as HTMLButtonElement,
  openSetup: () => { if (store.view !== "routing") navigate("routing"); },
  isBlocked: () => proxyControlsPending() || runtimeActionInFlight || networkModeSwitching || settingsSaving || manualModeSwitching || sessionResumePresentation(sessionResumeStatus).busy,
  globalControl: () => proxyControlSnapshot?.route,
  contextKey: () => [runtimeMutationRevision, store.activeProfile?.profile.id, store.activeProfile?.profile.activeRevisionId, store.activeProfile?.profile.routingMode,
    store.runtime?.phase, store.runtime?.pid, store.runtime?.startedAt, store.settings?.networkMode,
    store.systemProxy?.active, store.tunHelper?.state, store.tunHelper?.runtimeRunning, sessionResumePresentation(sessionResumeStatus).busy].join('/'),
  onStatus: state => {
    const previous = verifiedIngress?.state;
    verifiedIngress = state?.ingress ?? null;
    if (state && (previous !== state.ingress.state || proxyControlSnapshot?.route?.enabled !== state.document.enabled)) void refreshProxyControls();
    queueMicrotask(() => { renderHeader(); renderOverview(); });
  },
  busyChanged: busy => { domainRouteChanging = busy; renderHeader(); },
  reportError: text => { if (store.view !== 'routing') toast(text, 'error'); },
});


const ruleManager = mountRuleManager($("#rules-view")!, {
  api,
  confirm: confirmAction,
  error: errorMessage,
  onApplied: async () => {
    if (store.runtime?.phase === "running") await refreshRules();
  },
});

let healthInteraction = false;
let openAiPolicyMarkup = "";
$("#openai-policy-card")!.addEventListener('pointerdown', () => { healthInteraction = true; });
$("#openai-policy-card")!.addEventListener('keydown', event => {
  if (['Enter', ' '].includes(event.key) && (event.target as HTMLElement).closest('button, summary')) healthInteraction = true;
});
window.addEventListener('blur', () => {
  if (healthInteraction) { healthInteraction = false; renderOpenAiPolicy(); }
});
for (const event of ['pointerup', 'pointercancel', 'keyup']) document.addEventListener(event, () => {
  if (!healthInteraction) return;
  // Click is dispatched before the next task, so its original button remains mounted.
  setTimeout(() => { healthInteraction = false; renderOpenAiPolicy(); }, 0);
});
function aiHealthContext(): NodeTestScope | null {
  const profile = store.activeProfile?.profile, runtime = store.runtime, mode = store.manualOutbound;
  if (!profile?.activeRevisionId || !profile.openaiPolicy.enabled || runtime?.phase !== 'running' || mode?.mode !== 'ai'
      || profile.routingMode === 'direct' || store.openAiTask?.running || runtimeActionInFlight || networkModeSwitching || settingsSaving || manualModeSwitching) return null;
  return { kind: 'ai', profileId: profile.id, revisionId: profile.activeRevisionId, modeRevision: mode.revision,
    runtimePid: runtime.pid, runtimeStartedAt: runtime.startedAt, routingMode: profile.routingMode };
}
const aiHealth = createAiHealth({ context: aiHealthContext, start: api.startAiHealthCheck, status: api.nodeTestStatus,
  cancel: api.cancelNodeTest, changed: () => { if (store.view === 'proxies') renderOpenAiPolicy(); }, error: errorMessage });

function nodeTestContext(): NodeTestScope | null {
  const profile = store.activeProfile?.profile, runtime = store.runtime, mode = store.manualOutbound;
  if (!profile?.activeRevisionId || runtime?.phase !== 'running' || mode?.mode !== 'manual' || mode.legacySelection || profile.routingMode === 'direct' || runtimeActionInFlight || networkModeSwitching || settingsSaving || manualModeSwitching) return null;
  return { profileId: profile.id, revisionId: profile.activeRevisionId, modeRevision: mode.revision, runtimePid: runtime.pid, runtimeStartedAt: runtime.startedAt, routingMode: profile.routingMode };
}
const nodeTests = mountNodeTest($("#manual-view")!, {
  context: nodeTestContext, start: api.startNodeTest, status: api.nodeTestStatus, cancel: api.cancelNodeTest,
  changed: () => { if (store.view === 'manual') renderProxies(); }, error: errorMessage,
});
// Share one timer across mutually exclusive views. Explicit checks and writes never
// wait for the background cadence; do not make a status request on a hidden surface.
const shouldReadProgress = testProgressGate();
function readVisibleProgress(force = false) {
  const view = store.view;
  const visible = !appLifecycle.paused && !document.hidden;
  const scope = !visible ? null : view === "manual" ? nodeTestContext() : view === "proxies" ? aiHealthContext() : null;
  const health = scope && view === "proxies" ? aiHealth.view() : null;
  const active = Boolean(scope && (health ? health.pending || health.running || health.notice : nodeTests.busy()));
  if (shouldReadProgress(scope, performance.now(), force || active)) {
    if (view === "manual") void nodeTests.refresh();
    else void aiHealth.refresh();
  }
}
window.setInterval(readVisibleProgress, 800);

const manualOutbound = mountManualOutbound($("#manual-view")!, {
  read: api.manualOutbound,
  refreshAll: async () => { await refreshBase(); await refreshProxies(true); },
  write: async (mode, revision) => { runtimeMutationRevision++; manualModeSwitching = true; try { return await api.setManualOutbound(mode, revision); } catch (error) { toast(errorMessage(error), "error"); throw error; } finally { manualModeSwitching = false; runtimeMutationRevision++; } },
  confirm: confirmAction,
  error: errorMessage,
  changed: async state => { store.manualOutbound = state; store.proxies = null; overviewNodeDetails = {}; renderManualMode(); renderProxies(); await refreshBase(); },
});
$("#proxy-mode-restore")!.addEventListener("click", () => void manualOutbound.enableAi());
let manualProfileOptions = "";
function renderManualMode() {
  nodeTests.render();
  const ai = store.manualOutbound?.mode === "ai" && !store.manualOutbound?.legacySelection;
  ($("#proxy-mode-controls") as HTMLFieldSetElement).disabled = !ai;
  $("#proxy-mode-notice")!.hidden = ai;
  const importAi = $("#managed-subscription-openai") as HTMLInputElement;
  importAi.disabled = !ai;
  if (store.manualOutbound && store.view === "manual") manualOutbound.accept(store.manualOutbound);
  const select = $("#manual-profile") as HTMLSelectElement;
  if (store.view === "manual" && document.activeElement !== select) {
    const markup = "<option value=\"\"><!--i18n:ui-7671e6caf98971-->请选择配置</option>" + store.profiles.map(profile => `<option value="${escapeHtml(profile.id)}">${escapeHtml(profile.displayName)}${profile.source.type === 'remote_subscription' ? '' : ' · 本地 YAML'}</option>`).join('');
    // A health update should not rebuild a large native pop-up or reset type-ahead.
    if (markup !== manualProfileOptions) {
      select.innerHTML = markup;
      manualProfileOptions = markup;
    }
    select.value = store.activeProfile?.profile.id ?? '';
  }
  for (const id of ["home-routing-mode", "manual-routing-mode"]) document.querySelectorAll<HTMLButtonElement>(`#${id} button`).forEach(button => {
    button.disabled = !store.activeProfile || ai || Boolean(store.manualOutbound?.legacySelection);
    button.classList.toggle('is-active', button.dataset.routingMode === store.activeProfile?.profile.routingMode);
    button.setAttribute('aria-pressed', String(button.dataset.routingMode === store.activeProfile?.profile.routingMode));
  });
}

function navigate(view: ViewName) {
  if (view === "programs") view = "overview";
  const previousView = store.view;
  if (previousView === view) return;
  if (previousView === 'diagnostics') diagnosticsView.invalidate('已离开诊断页面，本次诊断已中断。');
  if (previousView !== view) { closeNodeDetails(); subscriptionEditor.close(); closeSubscriptionForm(false); }
  if (previousView !== view) viewNavigationRevision++;
  const scroller = $("#page-scroll");
  if (previousView !== view && scroller) {
    viewScrollPositions[previousView] = scroller.scrollTop;
  }
  store.view = view;
  document.documentElement.dataset.view = view;
  setLocalizedText($("#page-title")!, NAV_ITEMS.find((item) => item.id === view)!.label);
  $$(".nav-item").forEach((button) => {
    const active = button.dataset.view === view;
    button.classList.toggle("is-active", active);
    if (active) button.setAttribute("aria-current", "page");
    else button.removeAttribute("aria-current");
  });
  $$(".view-stack").forEach((element) =>
    element.classList.toggle("is-hidden", element.id !== `${view}-view`),
  );
  // Paint the cached view synchronously; fetch never controls navigation.
  // Only render the newly visible surface. In particular, never rebuild the entire
  // hidden profile selector when opening unrelated pages, or the table twice.
  if (view === "overview" || view === "manual" || view === "proxies" || view === "subscriptions") renderManualMode();
  switch (view) {
    case "overview": renderOverview(); break;
    case "profiles": renderProfiles(); break;
    case "subscriptions": renderSubscriptions(); break;
    case "settings": renderSettings(); break;
    case "manual":
    case "proxies": renderProxies(); break;
    case "rules": renderRules(); break;
    case "connections": renderConnections(); break;
  }
  if (view === "proxies") {
    void openAiCosts.refresh();
    void refreshOpenAiTask();
    if (store.runtime?.phase === "running") void refreshProxies();
  }
  if (view === "overview") void refreshProxies(true);
  if (view === "manual") { void manualOutbound.refresh(); void refreshProxies(true); }
  if (view === "manual" || view === "proxies") readVisibleProgress(true);
  if (view === "settings") void refreshSessionResume(true);
  if (view === "routing") void localRouting.refresh();
  if (view === "rules") {
    void ruleManager.refresh();
    if (store.runtime?.phase === "running") void refreshRules();
  }
  if (view === "connections" && store.runtime?.phase === "running") void refreshConnections();
  if (view === "logs") void refreshLogs();
  if (view === "diagnostics") void runDiagnostics();
  if (previousView !== view) restoreViewScroll(view);
}

$$<HTMLButtonElement>(".nav-item").forEach((button) =>
  button.addEventListener("click", () => navigate(button.dataset.view as ViewName)),
);
$("#global-refresh")!.addEventListener("click", () => void runProxyControl({ action: "refresh" }));
$("#global-start")!.addEventListener("click", () => void startRuntime("previous"));
$("#global-stop")!.addEventListener("click", () => void stopRuntime());
$("#global-system-proxy")!.addEventListener("click", () =>
  toggleGlobalNetworkMode("system_proxy"),
);
$("#global-tun")!.addEventListener("click", () => toggleGlobalNetworkMode("tun"));
$("#home-system-proxy")!.addEventListener("change", (event) => {
  const enabled = (event.target as HTMLInputElement).checked;
  if (enabled) void switchNetworkMode('system_proxy'); else void stopRuntime();
});
$("#home-tun")!.addEventListener("change", (event) => {
  const enabled = (event.target as HTMLInputElement).checked;
  if (enabled) void switchNetworkMode('tun'); else void stopRuntime();
});
$("#home-routing-mode")!.addEventListener("click", (event) => {
  const button = (event.target as HTMLElement).closest<HTMLButtonElement>(
    "[data-routing-mode]",
  );
  if (button?.dataset.routingMode) {
    void switchRoutingMode(
      button.dataset.routingMode as "global" | "rule" | "direct",
    );
  }
});
$("#manual-routing-mode")!.addEventListener('click', event => {
  const button = (event.target as HTMLElement).closest<HTMLButtonElement>('[data-routing-mode]');
  if (button && !button.disabled) void switchRoutingMode(button.dataset.routingMode as 'rule' | 'global' | 'direct').then(renderManualMode);
});
$("#manual-profile")!.addEventListener('change', async event => {
  const id = (event.target as HTMLSelectElement).value;
  if (!id || id === store.activeProfile?.profile.id) return;
  if (await confirmAction({title:'选用配置？', message:'将加载此配置的订阅策略组和分流规则，不自动开启系统代理或 TUN。',confirmLabel:'选用配置'})) await action('配置已选用', () => api.activateProfile(id));
  (event.target as HTMLElement).blur(); await refreshBase();
});
$("#proxy-groups")!.addEventListener('toggle', event => {
  const group = event.target as HTMLDetailsElement;
  if (group.open && !group.querySelector('.manual-node-list')) renderProxies();
}, true);
$("#proxy-groups")!.addEventListener('click', event => {
  const button = (event.target as HTMLElement).closest<HTMLElement>('[data-node-more]');
  if (button?.dataset.nodeMore) { const group = button.dataset.nodeMore; nodeLimits.set(group, (nodeLimits.get(group) ?? 200) + 200); renderProxies(); }
});
$("#manual-search")!.addEventListener('input', renderProxies);
$("#manual-sort")!.addEventListener('change', renderProxies);
$("#profiles-refresh")!.addEventListener("click", () => void pageRead("base-button", "#profiles-refresh", async () => { await refreshBase(); }));
$("#subscriptions-refresh-list")!.addEventListener("click", () => void pageRead("base-button", "#subscriptions-refresh-list", async () => { await refreshBase(); }));
$("#subscriptions-refresh-all")!.addEventListener("click", () => void refreshAllSubscriptions());
$("#subscriptions-run-safety")!.addEventListener("click", () => void runNetworkSafetyCheck());
$("#proxies-refresh")!.addEventListener("click", () => void pageRead("proxy-button", "#proxies-refresh", async () => { await refreshProxies(); }));
$("#proxies-current-node")!.addEventListener("click", showCurrentAiNode);
$("#rules-refresh")!.addEventListener("click", () => void refreshRules());
$("#connections-more")!.addEventListener('click', () => { connectionDisplayLimit += 200; renderConnections(); });
$("#rules-more")!.addEventListener('click', () => { ruleDisplayLimit += 200; renderRules(); });
$("#connections-refresh")!.addEventListener("click", () => void refreshConnections());
$("#run-diagnostics")!.addEventListener("click", () => void runDiagnostics());

$("#overview-go-subscriptions")!.addEventListener("click", () => navigate("subscriptions"));
$("#subscriptions-add")!.addEventListener("click", () => openSubscriptionForm());
$("#managed-subscription-cancel")!.addEventListener("click", () => closeSubscriptionForm());
const subscriptionDialog = $<HTMLDialogElement>("#managed-subscription-panel")!;
let subscriptionBackdropPress = false;
function subscriptionBackdropHit(event: MouseEvent): boolean {
  if (event.target !== subscriptionDialog) return false;
  const bounds = subscriptionDialog.getBoundingClientRect();
  return event.clientX < bounds.left || event.clientX > bounds.right || event.clientY < bounds.top || event.clientY > bounds.bottom;
}
subscriptionDialog.addEventListener("pointerdown", event => {
  subscriptionBackdropPress = event.isPrimary && event.button === 0 && subscriptionBackdropHit(event);
});
subscriptionDialog.addEventListener("pointerup", event => {
  subscriptionBackdropPress = subscriptionBackdropPress && event.isPrimary && subscriptionBackdropHit(event);
});
subscriptionDialog.addEventListener("pointercancel", () => { subscriptionBackdropPress = false; });
subscriptionDialog.addEventListener("click", event => {
  const dismiss = subscriptionBackdropPress && subscriptionBackdropHit(event);
  subscriptionBackdropPress = false;
  if (dismiss) closeSubscriptionForm();
});
subscriptionDialog.addEventListener("cancel", event => {
  event.preventDefault();
  subscriptionBackdropPress = false;
  closeSubscriptionForm();
});
$("#subscription-download-path")!.addEventListener("change", () => {
  $("#subscription-proxy-port-label")!.hidden = ($("#subscription-download-path") as HTMLSelectElement).value !== "local_proxy";
});
$("#managed-subscription-abort")!.addEventListener("click", event => {
  if (subscriptionImportTaskId) void cancelSubscriptionTask(subscriptionImportTaskId, event.currentTarget as HTMLButtonElement);
});
$("#managed-subscription-activate")!.addEventListener("change", () => {
  subscriptionActivationExplicit = true;
  subscriptionActivationReconciled = false;
  renderSubscriptionActivationHint();
});
$("#managed-subscription-form")!.addEventListener("submit", (event) => {
  event.preventDefault();
  if (!subscriptionDialog.open) return;
  renderSubscriptionActivationHint();
  const aiChoice = $<HTMLInputElement>("#managed-subscription-openai")!;
  void createSubscription(
    ($("#managed-subscription-name") as HTMLInputElement).value.trim(),
    ($("#managed-subscription-url") as HTMLInputElement).value.trim(),
    ($("#managed-subscription-ua") as HTMLInputElement).value.trim() || "clash.meta",
    !aiChoice.disabled && aiChoice.checked,
    ($("#managed-subscription-activate") as HTMLInputElement).checked,
  );
});

$("#load-sample")!.addEventListener("click", () => {
  ($("#yaml-source") as HTMLTextAreaElement).value = sampleProfile;
  setLocalizedText($("#yaml-summary")!, "已载入示例");
});
$("#yaml-file")!.addEventListener("change", (event) => {
  const file = (event.target as HTMLInputElement).files?.[0];
  if (!file) return;
  const reader = new FileReader();
  reader.onload = () => {
    ($("#yaml-source") as HTMLTextAreaElement).value = String(reader.result ?? "");
    ($("#inline-name") as HTMLInputElement).value = file.name.replace(/\.(ya?ml)$/i, "");
    setLocalizedText($("#yaml-summary")!, `${file.size.toLocaleString(formatLocale())} 字节`);
  };
  reader.readAsText(file);
});
$("#inspect-yaml")!.addEventListener("click", async () => {
  const source = ($("#yaml-source") as HTMLTextAreaElement).value;
  const summary = await action("", () => api.inspect(source));
  if (summary) {
    setLocalizedText($("#yaml-summary")!, `${summary.nodeCount} 节点 · ${summary.proxyGroupCount} 组 · ${summary.ruleCount} 规则`);
    toast(summary.warnings[0] ?? "配置结构检查通过", summary.warnings.length ? "info" : "success");
  }
});
$("#create-inline")!.addEventListener("click", () => void createInline());

$("#profile-list")!.addEventListener("click", async (event) => {
  const row = (event.target as HTMLElement).closest<HTMLElement>("[data-profile-id]");
  if (!row?.dataset.profileId) return;
  await openProfile(row, row.dataset.profileId);
});
$("#profile-detail")!.addEventListener("click", (event) => {
  const target = (event.target as HTMLElement).closest<HTMLElement>("[data-profile-action]");
  if (target) void handleProfileAction(target);
});

$("#subscription-manager-list")!.addEventListener("keydown", event => {
  if (event.key !== "Escape" || event.defaultPrevented || !(event.target instanceof Element)) return;
  const group = event.target.closest("tbody");
  const button = group?.querySelector<HTMLButtonElement>('.sub-more[aria-expanded="true"]');
  if (button) { event.preventDefault(); void handleSubscriptionAction(button); button.focus({preventScroll:true}); }
});

$("#subscription-manager-list")!.addEventListener("click", (event) => {
  const target = (event.target as HTMLElement).closest<HTMLElement>(
    "[data-subscription-action]",
  );
  if (target) void handleSubscriptionAction(target);
});

$("#confirmation-modal")!.addEventListener("click", (event) => {
  const target = event.target as HTMLElement;
  if (target.id === "confirmation-modal") {
    if (event.detail > 1) return; // Ignore the second click that opened this backdrop.
    closeConfirmation(false);
    return;
  }
  const button = target.closest<HTMLButtonElement>("[data-confirmation-action]");
  if (button?.dataset.confirmationAction === "cancel") closeConfirmation(false);
  if (button?.dataset.confirmationAction === "confirm") closeConfirmation(true);
});

$("#openai-policy-card")!.addEventListener("click", event => {
  const button = (event.target as HTMLElement).closest<HTMLButtonElement>("[data-ai-choose-replacement]");
  if (!button || button.disabled) return;
  const select = button.closest("#openai-policy-card")?.querySelector<HTMLSelectElement>("form[data-node-group] select");
  if (!select || select.disabled) return;
  select.focus();
  try { select.showPicker?.(); } catch { /* Older WebViews still expose the focused native control. */ }
});
$("#openai-policy-card")!.addEventListener("change", event => {
  const select = (event.target as HTMLElement).closest<HTMLSelectElement>("form[data-node-group] select");
  if (!select || select.disabled || currentNodeSelection()) return;
  aiNodeDraft = { context: nodeSelectionContext(), node: select.value };
  renderOpenAiPolicy();
});
document.addEventListener("submit", (event) => {
  const form = (event.target as HTMLElement).closest<HTMLFormElement>("form[data-node-group]");
  if (!form) return;
  event.preventDefault();
  const select = form.querySelector("select");
  const selected = select?.selectedOptions[0];
  const submit = form.querySelector<HTMLButtonElement>('button[type="submit"]');
  if (submit?.matches(":disabled") || !selected?.value || selected.disabled) return;
  // The form click is already delivered; paint pending state before the IPC.
  healthInteraction = false;
  void changeNode(form.dataset.nodeGroup!, selected.value, submit ?? undefined);
});
document.addEventListener("click", (event) => {
  const button = (event.target as HTMLElement).closest<HTMLButtonElement>("[data-node-auto]");
  if (button && !button.matches(":disabled")) void changeNode(button.dataset.nodeAuto!, null, button);
});
$("#overview-nodes-refresh")!.addEventListener("click", () => void pageRead("proxy-button", "#overview-nodes-refresh", async () => { await refreshProxies(); }));
$("#overview-nodes-content")!.addEventListener("change", event => {
  if ((event.target as HTMLElement).id !== "overview-node-group") return;
  overviewGroup = (event.target as HTMLSelectElement).value;
  (event.target as HTMLElement).blur();
  renderOverviewNodes();
  void refreshProxies(true);
});
$("#overview-nodes-content")!.addEventListener("click", event => {
  const target = (event.target as HTMLElement).closest<HTMLElement>("[data-overview-node-group], [data-overview-node-details]");
  if (target?.dataset.overviewNodeGroup) focusNodeGroup(target.dataset.overviewNodeGroup);
  else if (target?.dataset.overviewNodeDetails) void openNodeDetails(target.dataset.overviewNodeDetails);
});
$("#proxy-groups")!.addEventListener("click", async (event) => {
  const choice = (event.target as HTMLElement).closest<HTMLButtonElement>("[data-node-choice]");
  if (choice) {
    if (!choice.matches(":disabled")) await changeNode(choice.dataset.nodeGroup!, choice.dataset.nodeChoice!, choice);
    return;
  }
  const detailsButton = (event.target as HTMLElement).closest<HTMLButtonElement>(
    ".proxy-details",
  );
  if (detailsButton?.dataset.group) {
    await openNodeDetails(detailsButton.dataset.group);
    return;
  }
  const button = (event.target as HTMLElement).closest<HTMLButtonElement>(".proxy-delay");
  if (!button?.dataset.proxy || !button.dataset.proxyGroup || button.matches(":disabled")) return;
  if (!nodeTestContext()) {
    toast("节点测试尚未就绪，请等待当前操作结束后重试", "info");
    return;
  }
  const name = button.dataset.proxy;
  const result = await nodeTests.runSingle(button.dataset.proxyGroup, name, () => api.testProxyDelay(name));
  if (store.view !== "manual" || !result) return;
  if (result.kind === "failed") toast(errorMessage(result.error), "error");
  else toast(result.delayMs === null ? '本次暂未测得有效延迟' : `延迟：${result.delayMs} ms`, result.delayMs === null ? 'info' : 'success');
});

$("#openai-policy-card")!.addEventListener("click", async (event) => {
  const button = (event.target as HTMLElement).closest<HTMLButtonElement>(
    "[data-openai-action]",
  );
  const actionName = button?.dataset.openaiAction;
  if (!actionName || !store.activeProfile || button?.matches(":disabled")) return;
  if (actionName === "generate") {
    await startOpenAiGeneration();
  } else if (actionName === "cancel") {
    await cancelOpenAiGeneration();
  } else if (actionName === "health" || actionName === "health-cancel") {
    // The click has been delivered; do not wait for the pointer guard or a
    // focused select to release before showing that the request was accepted.
    healthInteraction = false;
    await aiHealth.run(actionName === "health-cancel");
  } else if (actionName === "details") {
    showCurrentAiNode();
  } else if (actionName === "disable") {
    const policy = await action("OpenAI 自动灾备已停用", () =>
      api.disableOpenAiPolicy(store.activeProfile!.profile.id),
    );
    if (policy) {
      await refreshBase();
      if (store.runtime?.phase === "running") {
        await Promise.all([refreshProxies(), refreshRules()]);
      }
    }
  }
});

$("#node-details-modal")!.addEventListener("click", async (event) => {
  const target = event.target as HTMLElement;
  if (target.id === "node-details-modal") {
    closeNodeDetails();
    return;
  }
  const button = target.closest<HTMLButtonElement>("[data-node-modal-action]");
  const actionName = button?.dataset.nodeModalAction;
  const details = store.nodeDetails;
  if (!actionName) return;
  if (actionName === "close") {
    closeNodeDetails();
  } else if (actionName === "retest" && details) {
    const context = nodeDetailsContext(details.group);
    const ticket = nodeDetailsSession.refresh(context);
    if (ticket === null) return;
    button!.disabled = true;
    try {
      await api.testProxyDelay(details.nodeName);
      if (!nodeDetailsSession.accepts(ticket, nodeDetailsContext(details.group))) return;
      const updated = await api.currentNodeDetails(details.group);
      if (!nodeDetailsSession.accepts(ticket, nodeDetailsContext(details.group))) return;
      store.nodeDetails = updated;
      renderNodeDetails();
      $("#node-details-modal [data-node-modal-action='retest']")?.focus();
    } catch (error) {
      if (nodeDetailsSession.accepts(ticket, nodeDetailsContext(details.group))) toast(errorMessage(error), "error");
    } finally { nodeDetailsSession.settle(ticket); if (button?.isConnected) button.disabled = false; }
  } else if (actionName === "switch" && details) {
    focusNodeGroup(details.group);
  }
});

document.addEventListener("keydown", (event) => {
  if (subscriptionDialog.open) {
    // Some WebViews let Tab leave the document for host/browser chrome.
    // Keep the modal's visible controls in a keyboard loop; native cancel owns Escape.
    if (event.key === "Tab") {
      const controls = [...subscriptionDialog.querySelectorAll<HTMLElement>(
        "button, input, select, textarea, summary, a[href], [tabindex]",
      )].filter(control => {
        const collapsed = control.closest("details:not([open])");
        return control.tabIndex >= 0 && !control.matches(":disabled") && control.getClientRects().length > 0 &&
          (!collapsed || collapsed.querySelector(":scope > summary")?.contains(control));
      });
      const first = controls[0], last = controls[controls.length - 1];
      if (first && last && (!subscriptionDialog.contains(document.activeElement) ||
          document.activeElement === (event.shiftKey ? first : last))) {
        event.preventDefault();
        (event.shiftKey ? last : first).focus();
      }
    }
    return;
  }
  if (event.key === "Tab" && !$("#node-details-modal")!.classList.contains("is-hidden")) {
    const controls = $$<HTMLButtonElement>("#node-details-modal button:not(:disabled)");
    const first = controls[0], last = controls[controls.length - 1];
    if (first && last && ((event.shiftKey ? document.activeElement === first : document.activeElement === last)
        || !$("#node-details-modal")!.contains(document.activeElement))) {
      event.preventDefault(); (event.shiftKey ? last : first).focus();
    }
  }
  if (event.key === "Tab" && !$("#confirmation-modal")!.classList.contains("is-hidden")) {
    const controls = $$<HTMLButtonElement>("#confirmation-modal button:not(:disabled)");
    const first = controls[0], last = controls[controls.length - 1];
    if (first && last && ((event.shiftKey ? document.activeElement === first : document.activeElement === last)
        || !$("#confirmation-modal")!.contains(document.activeElement))) {
      event.preventDefault();
      (event.shiftKey ? last : first)?.focus();
    }
  }
  if (event.key === "Escape" && !$("#confirmation-modal")!.classList.contains("is-hidden")) {
    closeConfirmation(false);
    return;
  }
  if (event.key === "Escape" && !$("#node-details-modal")!.classList.contains("is-hidden")) {
    closeNodeDetails();
  }
});

$("#rule-search")!.addEventListener("input", () => { ruleDisplayLimit = 200; renderRules(); });
$("#connections-body")!.addEventListener("click", async (event) => {
  const button = (event.target as HTMLElement).closest<HTMLButtonElement>(".close-connection");
  if (!button?.dataset.connectionId || button.disabled) return;
  const id = button.dataset.connectionId;
  if (!(store.connections?.connections as {id: string}[] | undefined)?.some(c => c.id === id)) return;
  if (closingConnections.has(id)) return;
  closingConnections.add(id);
  button.disabled = true; setLocalizedText(button, '正在关闭…');
  try { await action("连接已关闭", () => api.closeConnection(id)); }
  finally { closingConnections.delete(id); button.disabled = false; setLocalizedText(button, '关闭'); }
  await refreshConnections();
});


async function manageTunHelper(operation: () => Promise<unknown>, message: string) {
  if (store.appInfo?.targetOs !== "macos" || networkModeSwitching || runtimeActionInFlight || settingsSaving || !canStartRuntime(store.runtime)) return;
  runtimeActionInFlight = true;
  runtimeMutationRevision++;
  renderHeader(); renderOverview(); renderTunHelper();
  try {
    await operation();
    store.tunHelper = await api.tunHelperStatus();
    toast(store.tunHelper.state === "ready" || store.tunHelper.state === "not_installed"
      ? message : store.tunHelper.message, store.tunHelper.state === "ready" || store.tunHelper.state === "not_installed" ? "success" : "info");
  } catch (error) {
    connectionFeedback.showError(error);
  } finally {
    runtimeActionInFlight = false;
    runtimeMutationRevision++;
    renderHeader(); renderOverview(); renderTunHelper();
    void refreshBase();
  }
}

$("#tun-helper-install")!.addEventListener("click", () => manageTunHelper(api.installTunHelper, "TUN 辅助服务已提交安装，请核对授权状态"));
$("#tun-helper-repair")!.addEventListener("click", () => manageTunHelper(api.repairTunHelper, "辅助服务已与当前版本关联并通过身份核对"));
$("#tun-helper-open-settings")!.addEventListener("click", async () => {
  if (store.appInfo?.targetOs !== "macos") return;
  await action("", () => api.openTunHelperSettings());
});
$("#tun-helper-uninstall")!.addEventListener("click", async (event) => {
  if (store.appInfo?.targetOs !== "macos" || networkModeSwitching || runtimeActionInFlight || settingsSaving || !canStartRuntime(store.runtime)) return;
  const confirmed = await confirmAction({
    title: "卸载 TUN 辅助服务",
    message: "卸载后 TUN 模式将停止使用，Manual 与系统代理不受影响。",
    confirmLabel: "确认卸载",
    returnFocus: event.currentTarget as HTMLElement,
  });
  if (!confirmed) return;
  // Check the mutation gate again after the user-facing confirmation.
  await manageTunHelper(api.uninstallTunHelper, "TUN 辅助服务已卸载");
});

$("#app-update-check")!.addEventListener("click", () => {
  void checkForAppUpdate();
});

$("#app-update-open")!.addEventListener("click", async () => {
  const update = store.appUpdate;
  if (!update) return;
  await action("已打开 Serylane 下载中心", () =>
    api.openOfficialRelease(update.source, update.latestVersion),
  );
});

$("#update-preferences-form")!.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (appUpdateActionBusy || appUpdateChecking) return;
  appUpdateActionBusy = true;
  renderAppUpdate();
  try {
    store.settings = await api.saveUpdatePreferences(
      "hk",
      ($("#settings-auto-check-updates") as HTMLInputElement).checked,
      ($("#settings-auto-download-updates") as HTMLInputElement).checked,
    );
    acceptAppUpdate(await api.appUpdateStatus());
    renderSettings();
    toast("更新偏好已保存；网络设置未改变", "success");
  } catch (error) { toast(errorMessage(error), "error"); }
  finally { appUpdateActionBusy = false; renderAppUpdate(); }
});

$("#app-update-download")!.addEventListener("click", () => { void downloadAppUpdate(); });
$("#app-update-cancel")!.addEventListener("click", async () => {
  await action("正在取消下载…", () => api.cancelAppUpdate());
});
$("#app-update-install")!.addEventListener("click", async (event) => {
  if (appUpdateActionBusy || !describeAppUpdate(appUpdateStatus).canInstall || !store.appUpdate) return;
  appUpdateActionBusy = true;
  renderAppUpdate();
  const version = store.appUpdate.latestVersion;
  const confirmed = await confirmAction({
    title: `安装 Serylane ${version}`,
    message: "Serylane 安装包已通过签名和 SHA-256 校验。继续后将暂时停止代理并重启 Serylane，正在进行的 Codex 对话、下载等连接可能中断。确认现在安装吗？",
    confirmLabel: "确认安装并重启",
    returnFocus: event.currentTarget as HTMLElement,
  });
  if (!confirmed) { appUpdateActionBusy = false; renderAppUpdate(); return; }
  const operationId = ++appUpdateOperationId;
  appUpdateStatus = { ...appUpdateStatus, phase: "installing", stage: "preflight" };
  const poll = window.setInterval(async () => {
    try { const status = await api.appUpdateStatus(); if (appUpdateActionBusy && operationId === appUpdateOperationId && status.phase === "installing") acceptAppUpdate(status); } catch { /* command reports errors */ }
  }, 500);
  renderAppUpdate();
  try { await api.installAppUpdate(version, true); }
  catch (error) {
    try { acceptAppUpdate(await api.appUpdateStatus()); }
    catch { acceptAppUpdate({ ...appUpdateStatus, phase: "failed", error: errorMessage(error) }); }
    toast(errorMessage(error), "error");
    await refreshBase();
  } finally { window.clearInterval(poll); appUpdateOperationId++; appUpdateActionBusy = false; renderAppUpdate(); }
});

$("#settings-startup-open")!.addEventListener("click", () => { void action("", api.openStartupSettings); });
$("#settings-startup-repair")!.addEventListener("click", async () => {
  if (startupRepairBusy || settingsSaving || startupModeDraft !== null || !startupStatus?.repairAvailable) return;
  startupRepairBusy = true;
  sessionResumeRevision++;
  renderSessionResume();
  try {
    const status = await action("", api.repairStartup);
    if (status) { startupStatus = status; toast(status.message, status.state === "registered" ? "success" : "info"); }
  } finally {
    startupRepairBusy = false;
    sessionResumeRevision++;
    renderSessionResume();
    void refreshSessionResume(true);
  }
});
document.querySelectorAll<HTMLInputElement>('[name="settings-network-mode"]').forEach((radio) => {
  radio.addEventListener("change", () => {
    if (radio.checked) ($("#settings-mode") as HTMLSelectElement).value = radio.value;
  });
});
$("#settings-startup-mode")!.addEventListener("change", () => {
  if (settingsSaving || !store.settings) return;
  const selected = ($("#settings-startup-mode") as HTMLSelectElement).value as StartupMode;
  startupModeDraft = selected === startupModeFromSettings(store.settings) ? null : selected;
  renderSessionResume();
});
$("#settings-startup-check")!.addEventListener("click", () => { void refreshSessionResume(true); });

$("#settings-form")!.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (!store.settings || settingsSaving || runtimeActionInFlight || networkModeSwitching || domainRouteChanging || themeController.snapshot.saving) return;
  const mode = ($("#settings-mode") as HTMLSelectElement).value as NetworkMode;
  const settings: AppSettings = {
    ...startupModeSettings(store.settings, startupModeDraft ?? startupModeFromSettings(store.settings)),
    networkMode: mode,
    mixedPort: Number(($("#settings-mixed-port") as HTMLInputElement).value),
    controllerPort: Number(($("#settings-controller-port") as HTMLInputElement).value),
    theme: themeController.snapshot.preference,
    showGlobalTraffic: ($("#settings-global-traffic") as HTMLInputElement).checked,
    diagnosticsRetentionDays: Number(
      ($("#settings-retention") as HTMLInputElement).value,
    ),
    appLogRetentionDays: Number(($("#settings-app-log-retention") as HTMLInputElement).value),
  };
  settingsSaving = true;
  runtimeMutationRevision++;
  sessionResumeRevision++;
  startupStatus = null;
  ($("#settings-startup-mode") as HTMLSelectElement).disabled = true;
  themeController.refresh();
  try {
    if (mode === "tun" && mode !== store.settings.networkMode) {
      if (!(await ensureTunHelperReady())) return;
    }
    // Validate and persist all fields together; a separate mode write could
    // otherwise succeed before invalid new ports reject the remaining fields.
    const updated = await action("设置已保存", () => api.updateSettings(settings));
    if (updated) {
      store.settings = updated;
      startupModeDraft = null;
      renderSettings();
      renderOverview();
      renderGlobalTraffic();
    }
  } finally {
    settingsSaving = false;
    runtimeMutationRevision++;
    ($("#settings-startup-mode") as HTMLSelectElement).disabled = false;
    themeController.refresh();
    void refreshSessionResume(true);
  }
});

window.setInterval(() => {
  if (document.hidden || appLifecycle.paused) return;
  void localRouting.refresh(true);
  if (sessionResumePresentation(sessionResumeStatus).busy) void refreshSessionResume();
  if (store.view === "logs") void refreshLogs();
  if (store.runtime?.phase === "running") {
    void refreshRuntimeOnly();
    if (store.view === "connections") void refreshConnections();
  }
}, 3_000);

window.setInterval(() => {
  if (!appLifecycle.paused && !document.hidden && store.openAiTask?.running) void refreshOpenAiTask();
}, 1_000);

window.setInterval(() => {
  if (appLifecycle.paused || proxyPolling || nodeSelectionBusy || document.hidden || !["overview", "proxies", "manual"].includes(store.view) || store.runtime?.phase !== "running") return;
  proxyPolling = true;
  void refreshProxies(true).finally(() => { proxyPolling = false; });
}, 10_000);

void listen<{ profileId: string; status: import("./types").SubscriptionStatus }>("subscription-usage-updated", (event) => {
  const record = store.subscriptions.find(s => s.profile.id === event.payload.profileId);
  if (!record) return;
  const incoming = newestSubscriptionStatus(record.status, event.payload.status);
  if (JSON.stringify(record.status) === JSON.stringify(incoming)) return;
  record.status = incoming;
  renderSubscriptions();
  if (overviewExtension && store.view === "overview" && store.activeProfile?.profile.id === record.profile.id) {
    overviewExtension.usage(record);
  }
});

void listen<GlobalTrafficSnapshot>("global-traffic", (event) => {
  store.globalTraffic = event.payload;
  renderGlobalTraffic();
});

void listen<SessionResumeStatus>("session-resume-status", (event) => {
  sessionResumeRevision++;
  sessionResumeStatus = event.payload;
  renderSessionResume();
  renderHeader();
  if (!sessionResumePresentation(event.payload).busy) void refreshBase();
}).then(() => refreshSessionResume()).catch(() => { void refreshSessionResume(); });

void listen<NetworkSafetyReport>("network-safety-report", (event) => {
  store.networkSafety = event.payload;
  renderSubscriptions();
  // Diagnostics have a persistent status panel; do not race the enablement toast.
});

void listen<ConnectionFeedback>("connection-feedback", event => {
  connectionFeedback.accept(event.payload);
}).then(() => refreshConnectionFeedback()).catch(() => { void refreshConnectionFeedback(); });

void listen<ProxyControlSnapshot>("proxy-control-state", event => acceptProxyControl(event.payload))
  .then(() => refreshProxyControls()).catch(() => { void refreshProxyControls(); });

void listen<boolean>("proxy-stop-finished", event => { void refreshAfterNativeStop(event.payload); }).catch(() => {});

void listen("tun-helper-changed", () => { void refreshRuntimeOnly().catch(() => {}); }).catch(() => {});

void listen("gpui-profile-changed", () => { void refreshBase(); });
void listen("tray-ai-changed", () => { void refreshBase(); });
void listen<string>("navigate-view", (event) => {
  if (event.payload === "proxies" || event.payload === "ai-details") {
    navigate("proxies");
    const revision = viewNavigationRevision;
    void refreshBase().then(() => {
      if (event.payload === "ai-details" && store.view === "proxies" && revision === viewNavigationRevision) showCurrentAiNode();
    });
    return;
  }
  if (event.payload === "overview" || event.payload === "routing") navigate(event.payload);
});

void refreshBase();
void listen("app-update-changed", () => { void refreshAppUpdateStatus(); })
  .then(refreshAppUpdateStatus).catch(refreshAppUpdateStatus);

document.addEventListener('visibilitychange', () => {
  readVisibleProgress(true);
  if (!document.hidden) { renderUpdateNotice(); void refreshAppUpdateStatus(); void refreshBase(); if (store.view === 'connections') void refreshConnections(); }
});

// Subscribe before the snapshot read; generation ordering handles their race.
void (async () => {
  await listen<LifecycleSnapshot>("app-lifecycle", event => {
    if (!appLifecycle.update(event.payload)) return;
    overviewExtension?.visibility();
    if (appLifecycle.paused) diagnosticsView.invalidate('会话正在结束或安装更新，本次诊断已中断。');
  });
  if (appLifecycle.update(await api.lifecycle())) overviewExtension?.visibility();
})().catch(() => { /* Native admission remains authoritative if the WebView is closing. */ });
