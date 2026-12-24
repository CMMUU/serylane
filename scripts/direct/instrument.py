"""Runner-only instrumentation. Installed app still uses normal startup, GPUI and IPC."""
from pathlib import Path
from install import ROOT, require


def patch(path, original, replacement):
    text = path.read_text(encoding="utf-8")
    require(text.count(original) == 1)
    path.write_text(text.replace(original, replacement), encoding="utf-8")


def instrument(root):
    here = Path(__file__).parent
    lib = root / "src-tauri/src/lib.rs"
    patch(lib, "tauri::generate_handler![", "tauri::generate_handler![qa_pass, qa_finish,")
    with lib.open("a", encoding="utf-8") as target:
        target.write("\n" + (here / "qa_hooks.rs").read_text(encoding="utf-8"))
    patch(root / "index.html", "</body>", '<script type="module" src="/src/qa_webview.js"></script></body>')
    (root / "src/qa_webview.js").write_bytes((here / "qa_webview.js").read_bytes())
    patch(root / "src-gpui/src/dashboard.rs", """if task.await.is_err() {
                std::process::exit(1);
            }
            cx.update(|cx| cx.activate(true));""", (here / "qa_dashboard.rs").read_text(encoding="utf-8"))
    marker = "let storage = AppStorage::from_app(app.handle()).map_err(|error| error.to_string())?;"
    patch(lib, marker, marker + "\n            qa_second_subscription(&storage);")
