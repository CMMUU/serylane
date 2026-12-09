import { invoke } from "@tauri-apps/api/core";

// All approvals are initiated here, from the visible local application.
// Never interpolate broker-supplied data into HTML or execute it as markup.
export const mcpSettingsMarkup = `
  <article class="panel" id="mcp-settings-panel">
    <div class="panel-heading"><div><div class="section-label">MCP · LOCAL</div><h2>MCP 控制 / MCP control</h2></div></div>
    <p class="hint">默认关闭。仅配对本机客户端；获取受管订阅与节点的脱敏状态。所选探测工具每次配对最多使用 16 次；写入须逐次批准，可能中断网络的操作需特别核对。退出应用不会自动启动代理。</p>
    <p class="hint">Off by default. Pair trusted local clients for redacted profile and node reads. Selected probes share a 16-call pairing quota. Approve writes individually. Network operations can interrupt traffic. Closing a client never starts or stops the core.</p>
    <p id="mcp-settings-status" role="status" aria-live="polite">MCP</p>
    <div class="toolbar">
      <button type="button" class="button button-primary" id="mcp-settings-enable">Enable / 启用</button>
      <button type="button" class="button button-danger" id="mcp-settings-disable">Revoke all / 撤销全部</button>
      <button type="button" class="button button-quiet" id="mcp-settings-refresh">Refresh / 刷新</button>
    </div>
    <div id="mcp-settings-sessions"></div>
    <div id="mcp-settings-requests"></div>
    <p class="hint">Register a provider in this window only. Do not paste subscription URLs into an agent prompt. / 仅在此注册 HTTPS 订阅，勿向 Agent 发送订阅 URL。</p>
    <label for="mcp-settings-session">Paired session / 已配对会话</label>
    <select id="mcp-settings-session"></select>
    <label for="mcp-settings-url">Subscription URL / 订阅地址</label>
    <input id="mcp-settings-url" type="password" autocomplete="off" spellcheck="false" maxlength="8192" />
    <button type="button" class="button button-quiet" id="mcp-settings-register">Register subscription reference / 注册引用</button>
    <p id="mcp-settings-reference" role="status" aria-live="polite"></p>
  </article>`;

type Session = { id: string; approved: boolean };
type Pending = { requestId: string; digest: string; session: string; tool: string; level: string; preview: unknown; approved: boolean };
type Broker = { tools: string[]; profiles: {id:string;name:string}[]; ready: boolean; enabled: boolean; ledgerHealthy: boolean; sessions: Session[]; pending: Pending[] };

export function mountMcpSettings(root: HTMLElement) {
  const el = <T extends HTMLElement = HTMLElement>(id: string) => root.querySelector<T>(`#${id}`)!;
  const status = el("mcp-settings-status");
  const sessionList = el("mcp-settings-sessions");
  const requestList = el("mcp-settings-requests");
  const select = el<HTMLSelectElement>("mcp-settings-session");
  const url = el<HTMLInputElement>("mcp-settings-url");
  const reference = el("mcp-settings-reference");
  const enable = el<HTMLButtonElement>("mcp-settings-enable");
  const disable = el<HTMLButtonElement>("mcp-settings-disable");
  const register = el<HTMLButtonElement>("mcp-settings-register");
  let busy = false;

  function paragraph(parent: HTMLElement, text: string) {
    const p = document.createElement("p");
    p.textContent = text;
    p.style.overflowWrap = "anywhere";
    parent.append(p);
  }
  function button(parent: HTMLElement, title: string, action: () => Promise<void>) {
    const control = document.createElement("button");
    control.type = "button";
    control.className = "button button-quiet";
    control.textContent = title;
    control.addEventListener("click", () => void run(action));
    parent.append(control);
  }
  async function refresh() {
    try {
      const live = await invoke<Broker>("mcp_ui_state");
      status.textContent = !live.ready || !live.ledgerHealthy ? "Unavailable / 不可用" : live.enabled ? "Enabled · local only / 已启用（仅本机）" : "Disabled / 已关闭";
      enable.disabled = live.enabled || !live.ready || !live.ledgerHealthy;
      disable.disabled = !live.enabled;
      register.disabled = !live.sessions.some(s => s.approved);
      sessionList.replaceChildren();
      requestList.replaceChildren();
      const selected = select.value;
      select.replaceChildren();
      for (const session of live.sessions) {
        const row = document.createElement("div");
        row.className = "panel";
        paragraph(row, `Local client / 本机客户端: ${session.id}`);
        paragraph(row, session.approved ? "Approved selected scope / 已授权所选范围" : "Pair only if this ID matches the client you started. / 核对客户端显示的 ID 再批准。");
        if (!session.approved) {
          const checkbox = (title: string) => {
            const label = document.createElement("label");
            const box = document.createElement("input");
            box.type = "checkbox";
            label.append(box, document.createTextNode(title));
            row.append(label);
            return box;
          };
          const all = checkbox("All profiles and app-wide operations / 所有档案与全局操作");
          const profiles = live.profiles.map(p => ({ id:p.id, box:checkbox(p.name) }));
          const tools = live.tools.map(name => ({ name, box:checkbox(name) }));
          button(row, "Pair selected scope / 批准所选范围", () => invoke("mcp_ui_pair", {
            session:session.id, approved:true, grant:{
              tools:tools.filter(t=>t.box.checked).map(t=>t.name),
              profiles:all.checked ? null : profiles.filter(p=>p.box.checked).map(p=>p.id)
            }
          }));
        }
        button(row, "Revoke / 撤销", () => invoke("mcp_ui_pair", { session: session.id, approved: false }));
        sessionList.append(row);
        if (session.approved) {
          const option = document.createElement("option");
          option.value = session.id;
          option.textContent = session.id;
          select.append(option);
        }
      }
      if ([...select.options].some(option => option.value === selected)) select.value = selected;
      for (const pending of live.pending) {
        const row = document.createElement("div");
        row.className = "panel";
        paragraph(row, `Operation / 操作：${pending.tool} (${pending.level})`);
        paragraph(row, `Session / 会话：${pending.session}`);
        paragraph(row, "Review exact parameters. Network/profile/rules operations may reload the core, change routing, or interrupt connections. Refresh may also trigger already-enabled AI maintenance. / 请核对精确参数。涉及网络、配置和规则的操作可能重新加载核心、改变路由或中断连接。刷新可能触发已启用的 AI 策略维护。");
        const preview = document.createElement("pre");
        preview.textContent = JSON.stringify(pending.preview, null, 2);
        preview.style.whiteSpace = "pre-wrap";
        preview.style.overflowWrap = "anywhere";
        row.append(preview);
        if (!pending.approved) button(row, "Approve once / 单次批准", () => invoke("mcp_ui_approve", { requestId: pending.requestId, digest: pending.digest, approved: true }));
        else paragraph(row, "Approved; waiting for this exact request / 已批准，等待此精确请求");
        button(row, "Reject / 拒绝", () => invoke("mcp_ui_approve", { requestId: pending.requestId, digest: pending.digest, approved: false }));
        requestList.append(row);
      }
    } catch {
      // No arbitrary native error text, URLs or credentials in display/logs.
      status.textContent = "MCP state unavailable / MCP 状态不可用";
      enable.disabled = true;
      register.disabled = true;
      sessionList.replaceChildren();
      requestList.replaceChildren();
    }
  }
  async function run(action: () => Promise<void>) {
    if (busy) return;
    busy = true;
    try { await action(); await refresh(); }
    catch { status.textContent = "Request rejected or expired / 请求被拒绝或过期"; }
    finally { busy = false; }
  }
  enable.addEventListener("click", () => void run(() => invoke("mcp_ui_enable", { enabled: true })));
  disable.addEventListener("click", () => void run(async () => {
    await invoke("mcp_ui_enable", { enabled: false });
    reference.textContent = "";
    url.value = "";
  }));
  el("mcp-settings-refresh").addEventListener("click", () => void run(async () => {}));
  register.addEventListener("click", () => void run(async () => {
    const secret = url.value;
    url.value = "";
    const token = await invoke<string>("mcp_ui_register_subscription", { session: select.value, url: secret });
    // This is a one-use reference, NOT the subscription URL or a bearer token.
    reference.textContent = `Subscription reference / 一次性引用: ${token}`;
  }));
  return { refresh: () => void run(async () => {}) };
}
