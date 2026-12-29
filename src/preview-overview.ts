import type { ProxyPresentation } from "./proxy-state";
import type { CurrentNodeDetails, GlobalTrafficSnapshot, ProfileRecord, RuntimeStatus, SubscriptionOverview } from "./types";
import type { ProxyMap } from "./node-selection";

// The normal bundle has no extra listeners, styles, assets or host commands.
// Preview packaging substitutes atlas-overview for this no-op at build time.
export interface OverviewExtension {
  visibility(): void;
  header(presentation: ProxyPresentation, runtime: RuntimeStatus | null, busy: boolean): void;
  usage(source: SubscriptionOverview | undefined, profile?: ProfileRecord): void;
  nodes(profile: ProfileRecord | undefined, map: ProxyMap | null,
    group: string, details: Record<string, CurrentNodeDetails>): void;
  traffic(snapshot: GlobalTrafficSnapshot | null, enabled: boolean): void;
}
export function mountOverview(): OverviewExtension | null { return null; }
