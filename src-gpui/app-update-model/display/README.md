# Serylane application-update display fixture

This is a portable, dependency-free native display adapter, not an updater, not the Core Stable/Alpha switch, and not a production GPUI integration. It consumes deliberately synthetic metadata only. The existing WebView already contains the production presentation and control logic; its code, strings, defaults, update order and release workflow are unchanged.

## Read-only source contract

Observed at Serylane 0.7.54 baseline 6ebb6b87e434835cd22c247e8040e0ca05d300c2. Only application source declarations, not private settings or runtime data, were inspected.

- src/types.ts (334282a2aa3634e3d08a66ac9c8a325fa979735c1b5e896e20529a37c1b9d42b): AppUpdateInfo, AppUpdateStatus and UpdateSource.
- src/app-update.ts (b1116bf72c054eca7f9e70d93985ef09bc27eccf10dc46c68a31984839719827): ten phases, four reported sources, stage labels, busy progress, failure distinction and active download-only poll guard. The original background version-notice/dismissal and control actions remain incumbent and are not implemented here.
- src-tauri/src/app_update.rs (77d0619abf6e5603a42b1e6824a373e85cad85c934217aea25b1744a443eb065): strict unsigned X.Y.Z and v-tag, 256 MiB transfer bound, ten accepted manifest keys (six OS/architecture pairs; NSIS aliases and explicit MSI do not interchange), ordered availability, check no-op and clearing stale release on failure.
- src-tauri/src/app_update/transport.rs (cc1ff4e82c2adf56071650487b5f6fa9d85a17740175e44621507af6f2124ff4): download, integrity phase, retry and ready; src-tauri/src/app_update/transaction.rs (309e770407d059cd89c7bb096cd25145d9ab5ca178654f908b77e61831e4177f): preflight versus post-stop failure and restart distinction. No transaction/signature source was copied or invoked.
- scripts/updater_release.py (53660db6763ed6b29a154151f61f15a8d25a94b311a0b9fd539ccdc4c2f86c1e): target aliases independent of Core distribution.

Use Card::from_fixture for a single typed synthetic snapshot and StatusFeed to drive that display from asynchronous fixture responses. Stable tag fields cannot carry text, source and stage are enums, and all user-visible headings/details are static. The target is a separate preview input: the actual AppUpdateStatus does not carry a validated target. No locally detected target, URL, release content, network route, path, digest, signature status, error detail, token, installer or action flag crosses the display input.

Ready is an explicitly unverified sample; 100% is still pending. Unknown totals show indeterminate progress. A valid retry can reset the reported percentage. A stale completion or poll cannot replace the current display; accepted newer polls replace older ones, while fallback can change the displayed source without changing the displayed version pair. No-op check results restore the last settled view. Failed status is distinguished without inferring OS, application, traffic, rollback or installation outcome.

## Proposed isolated next tranche, not applied

Add one optional synthetic-only component under src-gpui/src/app_update_preview.rs, an opt-in fixture-app-update flag in src-gpui/Cargo.toml, a conditional Settings render in src-gpui/src/main.rs, and a dependency-free path crate under src-gpui/app-update-model/display/ (this package); update only the isolated lock and scoped gate records as separately approved. Keep the fixture label always visible; expose no live update controls, logs, network or installer. Locked/offline type-check flag on/off against the existing GPUI pin, then native visual/focus/localization acceptance only where approved. Any future binding to real status or approval shipping is a distinct tranche; no released artifact, signature, install or GUI claim is supported here.

Verify with cargo test --offline --locked --all-targets and cargo test --offline --locked --doc.
