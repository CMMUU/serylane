//! Native IME input for the command palette. Query and candidates never leave this process.
use super::workspace::Layout;
use super::*;
use std::{cell::Cell, ops::Range, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct Query {
    value: String,
    selection: Range<usize>, // UTF-8 byte offsets, converted only at GPUI's platform boundary
    pub marked: Option<Range<usize>>,
    pub selected: usize,
    pub(super) results: UniformListScrollHandle,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

fn index(s: &str, utf16: usize) -> usize {
    let mut consumed = 0;
    for (i, c) in s.char_indices() {
        consumed += c.len_utf16();
        if consumed > utf16 {
            return i;
        }
    }
    s.len()
}
fn bytes(s: &str, r: Range<usize>) -> Range<usize> {
    index(s, r.start)..index(s, r.end.max(r.start))
}
impl Query {
    fn utf16(&self, r: Range<usize>) -> Range<usize> {
        self.value[..r.start].encode_utf16().count()..self.value[..r.end].encode_utf16().count()
    }
    fn edit(
        &mut self,
        range: Option<Range<usize>>,
        s: &str,
        mark: bool,
        selection: Option<Range<usize>>,
    ) {
        let range = range
            .map(|r| bytes(&self.value, r))
            .or_else(|| self.marked.clone())
            .unwrap_or(self.selection.clone());
        if s.contains("://")
            || s.chars().any(char::is_control)
            || self.value.len() - range.len() + s.len() > 384
        {
            return;
        }
        self.value.replace_range(range.clone(), s);
        let end = range.start + s.len();
        self.selection = selection
            .map(|r| {
                let pick = bytes(s, r);
                range.start + pick.start..range.start + pick.end
            })
            .unwrap_or(end..end);
        self.marked = (mark && !s.is_empty()).then_some(range.start..end);
        self.selected = 0;
        self.results.scroll_to_item_strict(0, ScrollStrategy::Top);
    }
    fn previous(&self) -> usize {
        self.value[..self.selection.start]
            .grapheme_indices(true)
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0)
    }
    fn next(&self) -> usize {
        self.selection.end
            + self.value[self.selection.end..]
                .graphemes(true)
                .next()
                .map(str::len)
                .unwrap_or_default()
    }
}

fn line_for(s: &str, window: &Window, color: u32) -> ShapedLine {
    let run = TextRun {
        len: s.len(),
        font: window.text_style().font(),
        color: rgb(color).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(s.to_owned().into(), px(15.), &[run], None)
}

fn shift(line: &ShapedLine, caret: usize, w: Pixels) -> Pixels {
    (line.x_for_index(caret) - w + px(4.)).max(px(0.))
}

impl EntityInputHandler for Dashboard {
    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.sheet == Some(Sheet::Quick)
    }
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = bytes(&self.search.value, r);
        *actual = Some(self.search.utf16(r.clone()));
        Some(self.search.value[r].to_string())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.search.utf16(self.search.selection.clone()),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.search.marked.clone().map(|r| self.search.utf16(r))
    }
    fn unmark_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.search.marked = None;
        w.notify_text_input_changed(&self.focus);
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sheet != Some(Sheet::Quick) {
            return;
        }
        self.search.edit(r, s, false, None);
        w.notify_text_input_changed(&self.focus);
        cx.notify()
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        selection: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sheet != Some(Sheet::Quick) {
            return;
        }
        self.search.edit(r, s, true, selection);
        w.notify_text_input_changed(&self.focus);
        cx.notify()
    }
    fn set_selected_text_range(&mut self, r: Range<usize>, w: &mut Window, cx: &mut Context<Self>) {
        self.search.selection = bytes(&self.search.value, r);
        w.notify_text_selection_changed(&self.focus);
        cx.notify()
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.search.value.encode_utf16().count())
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        b: Bounds<Pixels>,
        w: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = line_for(&self.search.value, w, 0);
        let x = b.left() - shift(&line, self.search.selection.end, b.size.width);
        let r = bytes(&self.search.value, r);
        Some(Bounds::from_corners(
            point(x + line.x_for_index(r.start), b.top()),
            point(x + line.x_for_index(r.end), b.bottom()),
        ))
    }
    fn character_index_for_point(
        &mut self,
        pt: Point<Pixels>,
        w: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let b = self.search.bounds.get()?;
        let line = line_for(&self.search.value, w, 0);
        let i = line.closest_index_for_x(
            pt.x - b.left() + shift(&line, self.search.selection.end, b.size.width),
        );
        Some(self.search.utf16(0..i).end)
    }
}
#[derive(Clone, Copy)]
enum Hit {
    Page(Page),
    Row(usize),
}
impl Hit {
    fn intent(&self, v: &Dashboard) -> Intent {
        match self {
            Self::Page(p) => Intent::Go(*p),
            Self::Row(i) => Intent::Show(Sheet::Detail(v.frame.state.rows[*i].id)),
        }
    }
    fn label<'a>(&self, v: &'a Dashboard) -> (&'a str, &'static str, Glyph) {
        match self {
            Self::Page(p) => (
                if v.local.is_some() && *p == Page::Nodes {
                    "节点概览"
                } else {
                    p.label()
                },
                "页面",
                p.icon(),
            ),
            Self::Row(i) => (&v.frame.state.rows[*i].name, "订阅", Glyph::Globe),
        }
    }
}
impl Dashboard {
    fn hits(&self) -> Vec<Hit> {
        let needle = self.search.value.trim().to_lowercase();
        let mut hits = Vec::with_capacity(self.catalog.names.len().min(1024) + Page::ALL.len());
        for page in Page::ALL {
            let label = if self.local.is_some() && page == Page::Nodes {
                "节点概览"
            } else {
                page.label()
            };
            if label.contains(&needle) {
                hits.push(Hit::Page(page));
            }
        }
        hits.extend(
            self.catalog
                .names
                .iter()
                .enumerate()
                .filter(|(_, name)| needle.is_empty() || name.contains(&needle))
                .map(|(i, _)| Hit::Row(i)),
        );
        hits
    }

    pub(super) fn quick_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        if m.platform || m.control {
            match key {
                "a" => self.search.selection = 0..self.search.value.len(),
                "k" | "f" => self.close(w, cx),
                _ => return false,
            }
        } else {
            match key {
                "up" | "down" | "tab" | "pageup" | "pagedown" => {
                    let n = self.hits().len().max(1);
                    let i = self.search.selected.min(n - 1);
                    let step = if Layout::at(w.viewport_size()).short {
                        5
                    } else {
                        8
                    };
                    self.search.selected = match key {
                        "pageup" => i.saturating_sub(step),
                        "pagedown" => (i + step).min(n - 1),
                        "up" => (i + n - 1) % n,
                        "tab" if m.shift => (i + n - 1) % n,
                        _ => (i + 1) % n,
                    };
                    self.search
                        .results
                        .scroll_to_item(self.search.selected, ScrollStrategy::Nearest);
                }
                "enter" | "return" => {
                    let hits = self.hits();
                    if let Some(hit) =
                        hits.get(self.search.selected.min(hits.len().saturating_sub(1)))
                    {
                        self.act(hit.intent(self), w, cx);
                    }
                }
                "backspace" | "delete" => {
                    if self.search.selection.is_empty() {
                        if key == "backspace" {
                            self.search.selection.start = self.search.previous()
                        } else {
                            self.search.selection.end = self.search.next()
                        }
                    }
                    self.search.edit(None, "", false, None);
                }
                "right" | "left" | "home" | "end" => {
                    let pos = match key {
                        "home" => 0,
                        "end" => self.search.value.len(),
                        "left" if self.search.selection.is_empty() => self.search.previous(),
                        "right" if self.search.selection.is_empty() => self.search.next(),
                        "left" => self.search.selection.start,
                        _ => self.search.selection.end,
                    };
                    self.search.selection = pos..pos;
                }
                _ => return false,
            }
        }
        w.notify_text_input_changed(&self.focus);
        cx.notify();
        true
    }

    pub(super) fn quick_panel(&self, l: Layout, p: Ink, cx: &mut Context<Self>) -> Div {
        let handle = self.focus.clone();
        let state = cx.entity();
        let value = self.search.value.clone();
        let selection = self.search.selection.clone();
        let marked = self.search.marked.clone();
        let bounds = self.search.bounds.clone();
        let field = canvas(
            |_, _, _| (),
            move |b, _, w, cx| {
                bounds.set(Some(b));
                w.handle_input(&handle, ElementInputHandler::new(b, state), cx);
                let placeholder = value.is_empty();
                let line = if placeholder {
                    line_for("查找页面或订阅…", w, p.quiet)
                } else {
                    line_for(&value, w, p.strong)
                };
                let x = b.left() - shift(&line, selection.end, b.size.width);
                let x_for = |i| x + line.x_for_index(i);
                let at = x_for(selection.end);
                if !selection.is_empty() {
                    w.paint_quad(fill(
                        Bounds::from_corners(
                            point(x_for(selection.start), b.top()),
                            point(at, b.bottom()),
                        ),
                        rgb(p.tint),
                    ));
                }
                if let Some(r) = marked {
                    w.paint_quad(fill(
                        Bounds::from_corners(
                            point(x_for(r.start), b.bottom() - px(1.)),
                            point(x_for(r.end), b.bottom()),
                        ),
                        rgb(p.blue),
                    ));
                }
                let _ = line.paint(
                    point(x, b.top()),
                    b.size.height,
                    TextAlign::Left,
                    None,
                    w,
                    cx,
                );
                w.paint_quad(fill(
                    Bounds::new(
                        point(at, b.top() + px(2.)),
                        size(px(1.5), b.size.height - px(4.)),
                    ),
                    rgb(p.blue),
                ));
            },
        )
        .w_full()
        .h(px(26.));
        let input = row()
            .gap_3()
            .pb_3()
            .border_b_1()
            .border_color(rgb(p.line))
            .child(icon(Glyph::Find, 19., p.quiet))
            .child(
                div()
                    .id("query")
                    .role(Role::SearchInput)
                    .aria_label("查找页面或订阅")
                    .aria_value(self.search.value.clone())
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .cursor_text()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|v, e: &MouseDownEvent, w, cx| {
                            v.focus.focus(w, cx);
                            if let Some(pos) = v.character_index_for_point(e.position, w, cx) {
                                v.set_selected_text_range(pos..pos, w, cx)
                            }
                        }),
                    )
                    .child(field),
            )
            .child(
                text("Esc", 12., p.quiet)
                    .rounded(px(5.))
                    .bg(rgb(p.soft))
                    .px_2()
                    .py_1()
                    .id("quick-close")
                    .role(Role::Button)
                    .aria_label("关闭查找")
                    .cursor_pointer()
                    .on_click(cx.listener(|v, _, w, cx| v.close(w, cx))),
            );
        let mut panel = col().gap_2().child(input);
        let hits = self.hits();
        if hits.is_empty() {
            return panel.child(
                text("没有匹配项，试试订阅名称。", 14., p.quiet)
                    .text_center()
                    .py_6(),
            );
        }
        let limit = if l.short { 5 } else { 8 };
        let chosen = self.search.selected.min(hits.len() - 1);
        let n = hits.len();
        // Keep the command field fixed. The same list supports inertial scrolling,
        // a mouse wheel and arrow keys without materializing every matching row.
        panel = panel.child(
            uniform_list(
                "quick-results",
                n,
                cx.processor(move |view, range: Range<usize>, _, cx| {
                    range
                        .filter_map(|i| {
                            let hit = hits.get(i)?;
                            if let Hit::Row(index) = hit
                                && *index >= view.frame.state.rows.len()
                            {
                                return None;
                            }
                            let on = i == chosen;
                            let (title, kind, g) = hit.label(view);
                            let name = SharedString::from(title.to_owned());
                            let kind = match hit {
                                Hit::Page(_) => kind.to_owned(),
                                Hit::Row(pos) => format!("{kind} · {}", pos + 1),
                            };
                            let intent = hit.intent(view);
                            Some(
                                row().h(px(43.)).w_full().child(
                                    row()
                                        .id(("result", i))
                                        .role(Role::Button)
                                        .aria_label(format!("{name} · {kind}"))
                                        .aria_selected(on)
                                        .w_full()
                                        .h(px(38.))
                                        .gap_3()
                                        .rounded(px(8.))
                                        .px_3()
                                        .cursor_pointer()
                                        .when(on, |r| r.bg(rgb(p.tint)))
                                        .hover(move |s| s.bg(rgb(p.hover)))
                                        .child(icon(g, 17., if on { p.blue } else { p.quiet }))
                                        .child(
                                            bold(name, 14., if on { p.blue } else { p.body })
                                                .flex_1()
                                                .truncate(),
                                        )
                                        .child(text(kind, 12., p.quiet))
                                        .on_click(
                                            cx.listener(move |v, _, w, cx| v.act(intent, w, cx)),
                                        ),
                                ),
                            )
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .h(px((n.min(limit) * 43) as f32))
            .w_full()
            .track_scroll(&self.search.results),
        );
        panel.child(
            row()
                .pt_2()
                .border_t_1()
                .border_color(rgb(p.line))
                .justify_between()
                .child(text("↑ ↓ 选择    回车打开", 12., p.quiet))
                .child(text(format!("{} / {n}", chosen + 1), 12., p.quiet)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Query, bytes};
    #[test]
    fn compose_and_delete_whole_unicode_graphemes() {
        let mut q = Query::default();
        q.edit(None, "🔭", false, None);
        q.edit(None, "dong", true, Some(4..4));
        q.edit(None, "东京", false, None);
        assert_eq!(q.value, "🔭东京");
        assert_eq!(q.utf16(q.selection.clone()), 4..4);
        assert_eq!(bytes(&q.value, 1..2), 0..4);
        q.edit(None, "e\u{301}", false, None);
        q.selection.start = q.previous();
        q.edit(None, "", false, None);
        assert_eq!(q.value, "🔭东京");
        q.edit(None, "https://example.invalid", false, None);
        assert_eq!(q.value, "🔭东京");
    }
}
