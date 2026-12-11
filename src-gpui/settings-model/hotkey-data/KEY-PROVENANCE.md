# Pinned key-table provenance

Clash Verge Rev v2.5.10 commit
`c83f7ad529c7c9cb3d2d54a0955ef8c1b22a411b` provides the
[eight editable action IDs and row grammar](https://github.com/clash-verge-rev/clash-verge-rev/blob/c83f7ad529c7c9cb3d2d54a0955ef8c1b22a411b/src/components/setting/mods/hotkey-viewer.tsx#L18-L89)
and [app-owned macOS Q/W defaults](https://github.com/clash-verge-rev/clash-verge-rev/blob/c83f7ad529c7c9cb3d2d54a0955ef8c1b22a411b/src-tauri/src/core/hotkey.rs#L72-L98).
The [app lockfile](https://github.com/clash-verge-rev/clash-verge-rev/blob/c83f7ad529c7c9cb3d2d54a0955ef8c1b22a411b/Cargo.lock#L2715-L2729)
pins global-hotkey 0.8.0 with registry digest
`8c386b0a4a70cb2d39fffd74480f985b6f0bfbcb934b6a6b6b7e630e448f242e`.
That crate is **not** linked or executed. The regression fixture transcribes
the published [key spellings](https://github.com/tauri-apps/global-hotkey/blob/global-hotkey-v0.8.0/src/hotkey.rs#L214-L335)
from its source as semantic data only: 117 keys / 193 spellings tested
independently of the implementation, across three targets and case variants.
The [pinned modifier rules](https://github.com/tauri-apps/global-hotkey/blob/global-hotkey-v0.8.0/src/hotkey.rs#L154-L213)
determine terminal key/modifiers and macOS-vs-otherwise CmdOrCtrl. Tauri source
copyright 2022 Tauri Programme within The Commons Conservancy, dual MIT and
Apache-2.0; no original executable function or platform code was copied.
