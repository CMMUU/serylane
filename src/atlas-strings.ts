// Short UI copy for the preview surface only; never translate user-supplied names.
const en = {
  overview: "Network overview", core: "Core running", active: "Connected",
  change: "Switch node", disconnect: "Disconnect", start: "Connect", traffic: "Live traffic",
  controls: "Proxy controls", ago: "{s}s ago", now: "Now", usage: "Data plan",
  used: "Used", left: "Left", rule: "Rules", route: "AI routing", waiting: "Waiting for samples",
  paused: "Traffic monitor off", more: "Network controls", current: "Current node", since: "Core uptime",
  noNode: "No active node", latest: "Last measured delay", total: "System-wide traffic", motion: "Orbit animation"
};
type Copy = typeof en;
const pack = (values: string): Copy => {
  const parts = values.split("|");
  const keys = Object.keys(en);
  if (parts.length !== keys.length) throw Error("Incomplete overview translations");
  return Object.fromEntries(keys.map((key, index) => [key, parts[index]])) as Copy;
};
const strings: Record<string, Copy> = {
  "zh-Hans": pack("网络概览|内核正常|已连接|切换节点|断开连接|启动连接|实时流量|代理控制|{s} 秒前|现在|流量配额|已用|剩余|规则模式|AI 工具路由|等待流量采样|流量统计已关闭|网络控制|当前节点|内核运行时长|暂无生效节点|最近一次有效延迟|系统全局流量|轨道动效"),
  "zh-Hant": pack("網路概覽|核心正常|已連線|切換節點|中斷連線|啟動連線|即時流量|代理控制|{s} 秒前|現在|流量配額|已用|剩餘|規則模式|AI 工具路由|等待流量取樣|流量統計已關閉|網路控制|目前節點|核心執行時間|尚無生效節點|最近一次有效延遲|系統全域流量|軌道動效"),
  en,
  ja: pack("ネットワーク概要|コア稼働中|接続済み|ノード切替|切断|接続|通信速度|プロキシ制御|{s} 秒前|現在|通信量|使用済み|残り|ルール|AI ルーティング|計測待ち|通信量の計測はオフ|ネットワーク設定|現在のノード|コアの稼働時間|有効なノードなし|直近の遅延|システム全体の通信量|軌道アニメーション"),
  ko: pack("네트워크 개요|코어 실행 중|연결됨|노드 전환|연결 해제|연결|실시간 트래픽|프록시 제어|{s}초 전|현재|데이터 한도|사용|남음|규칙 모드|AI 라우팅|측정 대기 중|트래픽 모니터 꺼짐|네트워크 제어|현재 노드|코어 실행 시간|활성 노드 없음|최근 지연 시간|시스템 전체 트래픽|궤도 애니메이션"),
  de: pack("Netzwerkübersicht|Kern aktiv|Verbunden|Knoten wechseln|Trennen|Verbinden|Datenverkehr|Proxy-Steuerung|vor {s} s|Jetzt|Datenvolumen|Genutzt|Übrig|Regeln|KI-Routing|Warte auf Messwerte|Messung deaktiviert|Netzwerksteuerung|Aktiver Knoten|Kernlaufzeit|Kein aktiver Knoten|Letzte Latenz|Systemweiter Datenverkehr|Orbit-Animation"),
  fr: pack("Aperçu réseau|Moteur actif|Connecté|Changer de nœud|Déconnecter|Connecter|Débit en direct|Contrôle du proxy|Il y a {s} s|Maintenant|Forfait|Utilisé|Restant|Règles|Routage IA|En attente de mesures|Mesure désactivée|Commandes réseau|Nœud actuel|Durée du moteur|Aucun nœud actif|Dernière latence|Trafic du système|Animation orbitale"),
  es: pack("Resumen de red|Núcleo activo|Conectado|Cambiar nodo|Desconectar|Conectar|Tráfico en vivo|Control del proxy|Hace {s} s|Ahora|Cuota de datos|Usado|Restante|Reglas|Rutas de IA|Esperando datos|Monitor desactivado|Control de red|Nodo actual|Actividad del núcleo|Sin nodo activo|Última latencia|Tráfico del sistema|Animación orbital"),
  "pt-BR": pack("Visão da rede|Núcleo ativo|Conectado|Trocar nó|Desconectar|Conectar|Tráfego ao vivo|Controle de proxy|Há {s} s|Agora|Cota de dados|Usado|Restante|Regras|Roteamento de IA|Aguardando dados|Monitor desativado|Controle de rede|Nó atual|Tempo de atividade|Nenhum nó ativo|Última latência|Tráfego do sistema|Animação orbital"),
  ru: pack("Обзор сети|Ядро работает|Подключено|Сменить узел|Отключиться|Подключиться|Трафик|Прокси|{s} с назад|Сейчас|Пакет трафика|Исп.|Осталось|Правила|Маршруты ИИ|Ожидание данных|Монитор отключён|Управление сетью|Текущий узел|Время работы ядра|Нет активного узла|Последняя задержка|Общий трафик системы|Анимация орбиты"),
  ar: pack("نظرة عامة على الشبكة|النواة تعمل|متصل|تغيير العقدة|قطع الاتصال|اتصال|حركة البيانات|التحكم بالوكيل|قبل {s} ث|الآن|حصة البيانات|المستخدم|المتبقي|القواعد|توجيه الذكاء الاصطناعي|بانتظار البيانات|المراقبة متوقفة|عناصر تحكم الشبكة|العقدة الحالية|مدة عمل النواة|لا توجد عقدة نشطة|آخر زمن استجابة|حركة بيانات النظام|حركة المدار")
};
export const orbitCopy = () => strings[document.documentElement.lang] ?? en;
