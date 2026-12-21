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
            cx.update(|cx| cx.activate(true));""", """let handle = gpui::AnyWindowHandle::from(task.await.unwrap());
            cx.update(|cx| cx.activate(true));
            cx.background_executor().timer(std::time::Duration::from_millis(900)).await;
            handle.update(cx, |root, window, cx| {
                let view = root.downcast::<Dashboard>().ok().unwrap();
                assert_eq!(view.read(cx).0, [1, 1, 1, 1, 1, 3]);
                window.refresh();
                window.draw(cx).clear(cx);
                std::fs::write(std::env::var_os("QA_FRAME").unwrap(), b"drawn").unwrap();
                cx.quit();
            }).unwrap();""")
