#[cfg(feature = "fixture-app-update")]
mod app_update_preview;
#[cfg(feature = "fixture-display")]
mod config_preview;
#[cfg(feature = "fixture-core-metadata")]
mod core_metadata_preview;
mod fixture_routes;
mod navigation;
mod profile_order;
#[cfg(feature = "fixture-display")]
mod rules_preview;
mod settings_adapter;
#[cfg(test)]
mod settings_adapter_tests;
mod settings_page;
#[cfg(test)]
mod settings_page_tests;
mod subscription_drag;
mod subscription_landscape;
mod subscriptions;
mod theme;

use gpui::{
    App, Bounds, Context, FocusHandle, KeyDownEvent, Modifiers, Pixels, Role, ScrollHandle, Size,
    Subscription, Window, WindowAppearance, WindowBounds, WindowOptions, div, prelude::*, px, rgb,
    size, transparent_black,
};
use std::{cell::Cell, rc::Rc};

#[cfg(not(feature = "subscription-owned-readback"))]
use profile_order::FixtureOrder;
use serylane_appearance_projection::{Scheme, ThemeMode};
#[cfg(feature = "fixture-backup")]
use serylane_backup_preview_display as backup_preview;
use settings_page::{BUTTONS, FixtureSettings, mode_label};
#[cfg(feature = "subscription-owned-readback")]
use subscriptions::refresh_interaction::Interaction;

use fixture_routes::{SETTINGS_PAGE, shows_configuration_fixture};

struct Preview {
    motion: subscription_landscape::Motion,
    drag: Option<subscription_drag::Drag>,
    edge_pending: bool,
    #[cfg(feature = "subscription-owned-readback")]
    owned_scroll: ScrollHandle,
    _visibility: Subscription,
    _activation: Subscription,
    sidebar_focus: FocusHandle,
    sidebar_viewport: SidebarViewport,
    #[cfg(feature = "fixture-display")]
    rules: rules_preview::RulesPreview,
    #[cfg(feature = "fixture-display")]
    rules_focus: [FocusHandle; rules_preview::FOCUS_COUNT],
    theme_focus: FocusHandle,
    order_focus: FocusHandle,
    #[cfg(feature = "fixture-display")]
    configuration_focus: FocusHandle,
    #[cfg(feature = "fixture-display")]
    configuration_scroll: ScrollHandle,
    #[cfg(feature = "fixture-display")]
    configuration_filter_focus: [FocusHandle; config_preview::ChangeFilter::ALL.len()],
    #[cfg(feature = "fixture-display")]
    configuration_filter: config_preview::ChangeFilter,
    #[cfg(feature = "fixture-display")]
    configuration_report: config_preview::PageView,
    #[cfg(not(feature = "subscription-owned-readback"))]
    order: FixtureOrder,
    #[cfg(feature = "subscription-owned-readback")]
    owned_readback: Interaction,
    #[cfg(feature = "subscription-owned-readback")]
    refresh_focus: FocusHandle,
    selected: usize,
    settings_focus: [FocusHandle; BUTTONS.len()],
    settings: FixtureSettings,
    _appearance_subscription: Subscription,
    #[cfg(feature = "fixture-backup")]
    backup: backup_preview::BackupPreview,
    #[cfg(feature = "fixture-backup")]
    backup_focus: [FocusHandle; backup_preview::BUTTONS.len()],
    #[cfg(feature = "fixture-app-update")]
    app_update_scenario: app_update_preview::Scenario,
    #[cfg(feature = "fixture-app-update")]
    app_update_focus: [FocusHandle; app_update_preview::Scenario::ALL.len()],
    #[cfg(feature = "fixture-core-metadata")]
    core_metadata: core_metadata_preview::CorePreview,
    #[cfg(feature = "fixture-core-metadata")]
    core_metadata_focus: [FocusHandle; core_metadata_preview::Choice::ALL.len()],
    theme_override: Option<ThemeMode>,
    #[cfg(feature = "qa-smoke")]
    frames: u64,
}

fn shows_rules_fixture(page: usize) -> bool {
    cfg!(feature = "fixture-display") && navigation::PAGES.get(page) == Some(&"规则")
}

const fn window_scheme(appearance: WindowAppearance) -> Scheme {
    match appearance {
        WindowAppearance::Light | WindowAppearance::VibrantLight => Scheme::Light,
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Scheme::Dark,
    }
}

impl Preview {
    fn visible_theme(&self) -> ThemeMode {
        self.theme_override
            .unwrap_or_else(|| self.settings.saved_theme())
    }

    fn select_page(&mut self, index: usize) {
        self.drag = None;
        self.motion.pause();
        self.selected = index;
        if index == SETTINGS_PAGE {
            self.theme_override = None;
        }
    }

    fn toggle_preview_theme(&mut self) {
        if self.selected == SETTINGS_PAGE {
            self.settings.toggle_draft();
        } else {
            self.theme_override = Some(self.visible_theme().next());
        }
    }

    fn settings_controls(
        &self,
        palette: &theme::Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = self.settings.presentation();
        let controls = BUTTONS
            .into_iter()
            .enumerate()
            .map(|(index, (label, edit))| {
                let selected = self.settings.selected(edit);
                div()
                    .id(("fixture-setting", index))
                    .role(Role::Button)
                    .track_focus(&self.settings_focus[index])
                    .aria_label(if selected {
                        format!("{label}，已选中")
                    } else {
                        label.to_owned()
                    })
                    .px_2()
                    .py_1()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(|style| style.border_color(rgb(palette.accent)))
                    .bg(rgb(if selected { palette.bg } else { palette.soft }))
                    .text_color(rgb(if selected {
                        palette.accent
                    } else {
                        palette.text
                    }))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.settings_focus[index].focus(window, cx);
                        view.settings.edit(edit);
                        cx.notify();
                    }))
                    .child(label)
            });
        div()
            .id("fixture-settings")
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(12.))
            .bg(rgb(palette.panel))
            .child(div().text_lg().child("设置演示 · 合成数据"))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(self.settings.theme_boundary()),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child("更改只应用于本次预览；不写入设置或注册系统快捷键。"),
            )
            .child(view.saved)
            .child(view.draft)
            .child(div().flex().flex_wrap().gap_2().children(controls))
            .child(
                div()
                    .id("fixture-settings-feedback")
                    .role(Role::Status)
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(view.notice),
            )
            .when(view.contrast_fallback, |row| {
                row.child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette.accent))
                        .child("示例白色未满足对比度；仍使用主题默认色。"),
                )
            })
    }

    #[cfg(feature = "fixture-core-metadata")]
    fn core_metadata_controls(
        &self,
        palette: &theme::Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let controls = core_metadata_preview::Choice::ALL
            .into_iter()
            .enumerate()
            .map(|(index, choice)| {
                let selected = self.core_metadata.selected(choice);
                let label = choice.label();
                div()
                    .id(("fixture-core-metadata-choice", index))
                    .role(Role::Button)
                    .track_focus(&self.core_metadata_focus[index])
                    .aria_label(if selected {
                        format!("{label}，已选中")
                    } else {
                        label.to_owned()
                    })
                    .px_2()
                    .py_1()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(|style| style.border_color(rgb(palette.accent)))
                    .bg(rgb(if selected { palette.bg } else { palette.soft }))
                    .text_color(rgb(if selected {
                        palette.accent
                    } else {
                        palette.text
                    }))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.core_metadata_focus[index].focus(window, cx);
                        view.core_metadata.edit(choice);
                        cx.notify();
                    }))
                    .child(label)
            });
        let row = self.core_metadata.view();
        let card = div()
            .id("fixture-core-metadata-status")
            .role(Role::Status)
            .flex()
            .flex_col()
            .gap_1()
            .text_sm()
            .child(row.headline())
            .child(div().text_color(rgb(palette.muted)).child(row.detail()))
            .when_some(row.target_line(), |status, targets| status.child(targets))
            .when_some(row.family(), |status, family| {
                status.child(format!("样例构建系列：{family}"))
            });
        div()
            .id("fixture-core-metadata")
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(12.))
            .bg(rgb(palette.panel))
            .child(div().text_lg().child(core_metadata_preview::TITLE))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(core_metadata_preview::BOUNDARY),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(core_metadata_preview::scope_line()),
            )
            .child(div().flex().flex_wrap().gap_2().children(controls))
            .child(card)
    }

    #[cfg(feature = "fixture-app-update")]
    fn app_update_controls(
        &self,
        palette: &theme::Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let controls = app_update_preview::Scenario::ALL
            .into_iter()
            .enumerate()
            .map(|(index, scenario)| {
                let selected = self.app_update_scenario == scenario;
                let label = scenario.label();
                div()
                    .id(("fixture-app-update-scenario", index))
                    .role(Role::Button)
                    .track_focus(&self.app_update_focus[index])
                    .aria_label(if selected {
                        format!("{label}，已选中")
                    } else {
                        label.to_owned()
                    })
                    .px_2()
                    .py_1()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(|style| style.border_color(rgb(palette.accent)))
                    .bg(rgb(if selected { palette.bg } else { palette.soft }))
                    .text_color(rgb(if selected {
                        palette.accent
                    } else {
                        palette.text
                    }))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.app_update_focus[index].focus(window, cx);
                        if view.app_update_scenario != scenario {
                            view.app_update_scenario = scenario;
                            cx.notify();
                        }
                    }))
                    .child(label)
            });
        let section = div()
            .id("fixture-app-update")
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(12.))
            .bg(rgb(palette.panel))
            .child(div().text_lg().child(app_update_preview::TITLE))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(app_update_preview::BOUNDARY),
            )
            .child(div().flex().flex_wrap().gap_2().children(controls));
        let status = div()
            .id("fixture-app-update-status")
            .role(Role::Status)
            .flex()
            .flex_col()
            .gap_1()
            .text_sm();
        let card = match self.app_update_scenario.presentation() {
            Ok(view) => status
                .child(view.heading)
                .child(div().text_color(rgb(palette.muted)).child(view.detail))
                .child(format!("样例平台：{}", view.target))
                .when_some(view.versions, |row, versions| row.child(versions))
                .when_some(view.source, |row, source| {
                    row.child(format!("样例来源：{source}"))
                })
                .when_some(view.stage, |row, stage| {
                    row.child(format!("样例阶段：{stage}"))
                })
                .when_some(view.progress, |row, progress| {
                    row.child(format!("样例进度：{progress}%"))
                }),
            Err(_) => status.child("样例状态无效，未显示结果。"),
        };
        section.child(card)
    }

    #[cfg(feature = "fixture-backup")]
    fn backup_controls(
        &self,
        palette: &theme::Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = self.backup.view();
        let controls =
            backup_preview::BUTTONS
                .into_iter()
                .enumerate()
                .map(|(index, (label, edit))| {
                    let enabled = self.backup.enabled(edit);
                    let selected = self.backup.selected(edit);
                    div()
                        .id(("backup-fixture-action", index))
                        .role(Role::Button)
                        .track_focus(&self.backup_focus[index])
                        .aria_label(if selected {
                            format!("{label}，已选中")
                        } else if enabled {
                            label.to_owned()
                        } else {
                            format!("{label}，当前不可用")
                        })
                        .px_2()
                        .py_1()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(transparent_black())
                        .focus_visible(|style| {
                            style.border_color(rgb(if selected { palette.panel } else { palette.accent }))
                        })
                        .bg(rgb(if selected { palette.accent } else { palette.soft }))
                        .text_color(rgb(if selected {
                            palette.panel
                        } else if enabled {
                            palette.accent
                        } else {
                            palette.muted
                        }))
                        .when(enabled, |button| button.cursor_pointer())
                        .on_click(cx.listener(move |view, _, window, cx| {
                            if view.backup.enabled(edit) {
                                view.backup_focus[index].focus(window, cx);
                                view.backup.edit(edit);
                                cx.notify();
                            }
                        }))
                        .child(label)
                });
        let mut section = div()
            .id("fixture-backup-preview")
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(12.))
            .bg(rgb(palette.panel))
            .child(div().text_lg().child(backup_preview::TITLE))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(backup_preview::BOUNDARY),
            )
            .child(div().flex().flex_wrap().gap_2().children(controls))
            .child(
                div()
                    .id("fixture-backup-status")
                    .role(Role::Status)
                    .aria_label(view.notice)
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(view.notice),
            );
        if let Some(files) = view.file_line() {
            section = section.child(files);
        }
        if let Some(diff) = view.diff_line() {
            section = section.child(diff).child(
                div()
                    .id("fixture-backup-file-set")
                    .role(Role::Group)
                    .aria_label("文件集只读对照")
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(palette.muted))
                            .child("文件集对照 · 只显示固定样例名称与判断，不展示内容。"),
                    )
                    .children(self.backup.file_diff_lines().map(|(alias, comparison)| {
                        div().text_sm().child(format!("{alias} · {comparison}"))
                    })),
            );
        }
        section
    }

    #[cfg(feature = "fixture-display")]
    fn configuration_filter_controls(
        &self,
        palette: &theme::Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let controls = config_preview::ChangeFilter::ALL
            .into_iter()
            .enumerate()
            .map(|(index, filter)| {
                let selected = self.configuration_filter == filter;
                configuration_filter_button(index, filter, selected)
                    .track_focus(&self.configuration_filter_focus[index])
                    .px_2()
                    .py_1()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(palette.line))
                    .bg(rgb(if selected { palette.bg } else { palette.panel }))
                    .text_color(rgb(if selected {
                        palette.accent
                    } else {
                        palette.text
                    }))
                    .focus_visible(|style| style.border_color(rgb(palette.accent)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if !shows_configuration_fixture(view.selected) {
                            return;
                        }
                        view.configuration_filter_focus[index].focus(window, cx);
                        if select_configuration_filter(
                            &mut view.configuration_filter,
                            filter,
                            &view.configuration_scroll,
                        ) {
                            cx.notify();
                        }
                    }))
                    .child(filter.label())
            });
        div()
            .id("configuration-filter-controls")
            .role(Role::Group)
            .aria_label("按变更类型筛选配置差异")
            .flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .bg(rgb(palette.panel))
            .child(div().text_sm().child("差异筛选"))
            .children(controls)
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag.is_some() {
            if event.keystroke.key == "escape" {
                self.drag = None;
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        let modifiers = event.keystroke.modifiers;
        if (Modifiers {
            shift: false,
            ..modifiers
        })
        .modified()
        {
            return;
        }
        #[cfg(feature = "subscription-owned-readback")]
        if self.selected == navigation::SUBSCRIPTIONS && self.order_focus.is_focused(window) {
            let delta = match event.keystroke.key.as_str() {
                "up" => Some(-1),
                "down" => Some(1),
                _ => None,
            };
            if let Some(delta) = delta {
                if !event.is_held
                    && (if modifiers.shift {
                        self.owned_readback.move_selected(delta)
                    } else {
                        self.owned_readback.step(delta)
                    })
                {
                    if let Some(index) = self.owned_readback.selected_index() {
                        self.owned_scroll.scroll_to_item(index);
                    }
                    cx.notify();
                }
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
        }
        #[cfg(not(feature = "subscription-owned-readback"))]
        if self.selected == navigation::SUBSCRIPTIONS && self.order_focus.is_focused(window) {
            if let Some(action) =
                subscriptions::order_arrow_action(&event.keystroke.key, modifiers.shift)
            {
                if !event.is_held {
                    self.order.apply(action);
                    cx.notify();
                }
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
        }
        #[cfg(feature = "fixture-display")]
        if let Some(changed) = scroll_configuration_with_keyboard(
            &self.configuration_scroll,
            &event.keystroke.key,
            modifiers.shift,
            shows_configuration_fixture(self.selected)
                && self.configuration_focus.is_focused(window),
            self.configuration_scroll.bounds().size.height,
            self.configuration_scroll.max_offset().y,
        ) {
            if changed {
                cx.notify();
            }
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        #[cfg(feature = "fixture-app-update")]
        if self.selected == SETTINGS_PAGE {
            if let Some(current) = self
                .app_update_focus
                .iter()
                .position(|focus| focus.is_focused(window))
            {
                if let Some(next) =
                    app_update_preview::Scenario::keyboard_index(&event.keystroke.key, current)
                {
                    if !event.is_held {
                        self.app_update_focus[next].focus(window, cx);
                        self.app_update_scenario = app_update_preview::Scenario::ALL[next];
                        cx.notify();
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
            }
        }
        let previously_focused = self.sidebar_focus.is_focused(window);
        let Some(action) = navigation::key_action(
            &event.keystroke.key,
            modifiers.shift,
            event.is_held,
            previously_focused,
        ) else {
            return;
        };
        match action {
            navigation::KeyAction::NextFocus => window.focus_next(cx),
            navigation::KeyAction::PreviousFocus => window.focus_prev(cx),
            navigation::KeyAction::StepPage(delta) => {
                self.select_page(navigation::step(self.selected, delta));
                cx.notify();
            }
            navigation::KeyAction::ToggleTheme => {
                self.toggle_preview_theme();
                cx.notify();
            }
        }
        if reveal_after_sidebar_key(
            &action,
            previously_focused,
            self.sidebar_focus.is_focused(window),
        ) && self.sidebar_viewport.reveal(self.selected, window)
        {
            cx.notify();
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    #[cfg(feature = "subscription-owned-readback")]
    fn select_owned_subscription(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected == navigation::SUBSCRIPTIONS {
            self.order_focus.focus(window, cx);
            if self.owned_readback.select(index) {
                cx.notify();
            }
        }
    }

    #[cfg(feature = "subscription-owned-readback")]
    fn isolated_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected != navigation::SUBSCRIPTIONS {
            return;
        }
        let Ok(next) = self.owned_readback.request() else {
            return;
        };
        self.refresh_focus.focus(window, cx);
        cx.notify();
        // GPUI drains scheduled callbacks before painting. Schedule the
        // receipt after that paint so the pending state can be rendered.
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |view, _, cx| {
                if view.owned_readback.finish(next).is_ok() {
                    view.drag = None;
                    cx.notify();
                }
            });
        });
    }

    #[cfg(feature = "subscription-owned-readback")]
    fn refresh_control(
        &self,
        palette: &theme::Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("refresh-owned-subscriptions")
            .role(Role::Button)
            .aria_label("刷新隔离订阅列表")
            .aria_description("只读取演示内容，不联网或切换当前配置")
            .track_focus(&self.refresh_focus)
            .focus_visible(|style| style.border_color(rgb(palette.accent)))
            .border_1()
            .border_color(rgb(palette.line))
            .bg(rgb(palette.panel))
            .rounded(px(10.))
            .p_2()
            .cursor_pointer()
            .on_click(cx.listener(|view, _, window, cx| view.isolated_refresh(window, cx)))
            .child("刷新隔离订阅 · 不联网")
    }
}

#[cfg(feature = "fixture-display")]
const CONFIGURATION_SCROLL_KEYS: &str = "ArrowUp ArrowDown PageUp PageDown Home End";

#[cfg(feature = "fixture-display")]
fn configuration_review_region(
    pane: gpui::Stateful<gpui::Div>,
    palette: &theme::Palette,
) -> gpui::Stateful<gpui::Div> {
    pane.role(Role::ScrollView)
        .aria_label("配置差异预览")
        .aria_description("使用上下方向键滚动，PageUp 或 PageDown 翻页，Home 或 End 到首尾。")
        .aria_keyshortcuts(CONFIGURATION_SCROLL_KEYS)
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|style| style.border_color(rgb(palette.accent)))
}

/// Returns None for keys belonging to other controls; true only when an offset changed.
#[cfg(feature = "fixture-display")]
fn scroll_configuration_with_keyboard(
    scroll: &ScrollHandle,
    key: &str,
    shift: bool,
    focused: bool,
    viewport: Pixels,
    max_scroll: Pixels,
) -> Option<bool> {
    if !focused || shift {
        return None;
    }
    let mut offset = scroll.offset();
    // The pinned GPUI ScrollHandle uses negative offsets as content moves up.
    let step = px(32.).min(viewport);
    let next = match key {
        "up" => offset.y + step,
        "down" => offset.y - step,
        "pageup" => offset.y + viewport,
        "pagedown" => offset.y - viewport,
        "home" => px(0.),
        "end" => -max_scroll,
        _ => return None,
    }
    .clamp(-max_scroll, px(0.));
    if next == offset.y {
        return Some(false);
    }
    offset.y = next;
    scroll.set_offset(offset);
    Some(true)
}

#[cfg(feature = "fixture-display")]
fn configuration_filter_button(
    index: usize,
    filter: config_preview::ChangeFilter,
    selected: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(("configuration-diff-filter", index))
        .role(Role::Button)
        .aria_label(filter.label())
        .aria_toggled(if selected {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
}

#[cfg(feature = "fixture-display")]
fn select_configuration_filter(
    current: &mut config_preview::ChangeFilter,
    next: config_preview::ChangeFilter,
    scroll: &ScrollHandle,
) -> bool {
    if *current == next {
        return false;
    }
    *current = next;
    let mut offset = scroll.offset();
    offset.y = px(0.);
    scroll.set_offset(offset);
    true
}

#[cfg(all(test, feature = "fixture-display"))]
mod configuration_keyboard_accessibility {
    use super::*;
    use gpui::{Element, point};

    #[test]
    fn old_report_is_not_a_keyboard_target_and_existing_navigation_has_no_report_scroll() {
        let review = config_preview::review_fixture(config_preview::FixtureCase::Ready);
        let report = config_preview::render_panel(
            &theme::Theme::Light.colors(),
            &config_preview::page(&review),
            config_preview::ChangeFilter::All,
        );
        assert!(Element::id(&report).is_none());
        assert_eq!(report.a11y_role(), None);
        for key in ["pagedown", "pageup", "home", "end"] {
            assert_eq!(navigation::key_action(key, false, false, false), None);
        }
    }

    #[test]
    fn actual_review_region_advertises_the_keyboard_route_without_a_click_action() {
        let region =
            configuration_review_region(div().id("current-page"), &theme::Theme::Light.colors());
        assert_eq!(region.a11y_role(), Some(Role::ScrollView));
        let mut node = Default::default();
        region.write_a11y_info(&mut node);
        assert_eq!(node.label(), Some("配置差异预览"));
        assert_eq!(node.keyboard_shortcut(), Some(CONFIGURATION_SCROLL_KEYS));
        assert!(!node.supports_action(gpui::AccessibleAction::Click));
    }

    #[test]
    fn filter_buttons_expose_selected_state_and_keep_gpui_keyboard_click_dispatch() {
        use config_preview::ChangeFilter;
        for (index, filter) in ChangeFilter::ALL.into_iter().enumerate() {
            for selected in [true, false] {
                let button =
                    configuration_filter_button(index, filter, selected).on_click(|_, _, _| {});
                assert_eq!(button.a11y_role(), Some(Role::Button));
                assert!(Element::id(&button).is_some());
                let mut node = Default::default();
                button.write_a11y_info(&mut node);
                assert_eq!(node.label(), Some(filter.label()));
                assert_eq!(
                    node.toggled(),
                    Some(if selected {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                );
                assert!(node.supports_action(gpui::AccessibleAction::Click));
            }
        }
        for key in ["tab", "enter", "space"] {
            let scroll = ScrollHandle::new();
            assert_eq!(
                scroll_configuration_with_keyboard(&scroll, key, false, false, px(120.), px(300.)),
                None
            );
        }
        assert_eq!(navigation::key_action("enter", false, false, false), None);
        assert_eq!(navigation::key_action("space", false, false, false), None);
    }

    #[test]
    fn changing_filter_resets_the_native_report_scroll_but_reselecting_does_not() {
        use config_preview::ChangeFilter;
        let scroll = ScrollHandle::new();
        let mut filter = ChangeFilter::All;
        scroll.set_offset(point(px(-7.), px(-100.)));
        assert!(!select_configuration_filter(
            &mut filter,
            ChangeFilter::All,
            &scroll
        ));
        assert_eq!(scroll.offset(), point(px(-7.), px(-100.)));
        assert!(select_configuration_filter(
            &mut filter,
            ChangeFilter::Added,
            &scroll
        ));
        assert_eq!(filter, ChangeFilter::Added);
        assert_eq!(scroll.offset(), point(px(-7.), px(0.)));
        assert!(select_configuration_filter(
            &mut filter,
            ChangeFilter::All,
            &scroll
        ));
        assert_eq!(filter, ChangeFilter::All);
    }

    #[test]
    fn focused_keyboard_scrolling_drives_real_gpui_handle_to_both_ends() {
        let handle = ScrollHandle::new();
        handle.set_offset(point(px(-7.), px(0.)));
        let apply = |key, shift, focus| {
            scroll_configuration_with_keyboard(&handle, key, shift, focus, px(120.), px(300.))
        };
        assert_eq!(apply("pagedown", false, false), None);
        assert_eq!(apply("pagedown", true, true), None);
        for key in ["tab", "t", "enter", "space", "left", "right"] {
            assert_eq!(apply(key, false, true), None);
        }
        assert_eq!(handle.offset(), point(px(-7.), px(0.)));
        assert_eq!(apply("up", false, true), Some(false));
        assert_eq!(apply("down", false, true), Some(true));
        assert_eq!(handle.offset().y, px(-32.));
        assert_eq!(apply("up", false, true), Some(true));
        assert_eq!(handle.offset().y, px(0.));
        assert_eq!(apply("pagedown", false, true), Some(true));
        assert_eq!(handle.offset().y, px(-120.));
        assert_eq!(apply("end", false, true), Some(true));
        assert_eq!(handle.offset().y, px(-300.));
        assert_eq!(apply("pagedown", false, true), Some(false));
        assert_eq!(apply("pageup", false, true), Some(true));
        assert_eq!(handle.offset().y, px(-180.));
        assert_eq!(apply("home", false, true), Some(true));
        assert_eq!(handle.offset(), point(px(-7.), px(0.)));
        assert_eq!(
            scroll_configuration_with_keyboard(&handle, "end", false, true, px(120.), px(0.)),
            Some(false)
        );
    }
}

fn sidebar_region() -> gpui::Stateful<gpui::Div> {
    div()
        .id("primary-navigation")
        .role(Role::Navigation)
        .aria_label("主导航")
}

fn sidebar_page_item(index: usize, label: &'static str, current: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(("navigation", index))
        .role(Role::Button)
        .aria_label(if current {
            format!("{label}，当前页面")
        } else {
            label.to_owned()
        })
}

#[cfg(test)]
mod sidebar_accessibility {
    use super::*;
    use gpui::Element;

    #[test]
    fn old_clickable_row_without_role_has_no_accessibility_node() {
        let row = div()
            .id(("navigation", navigation::SUBSCRIPTIONS))
            .cursor_pointer()
            .on_click(|_, _, _| {});
        assert!(Element::id(&row).is_some());
        assert_eq!(row.a11y_role(), None);
    }

    #[test]
    fn frame_can_report_the_current_navigation_button_for_every_arrow_step() {
        let region = sidebar_region();
        assert_eq!(region.a11y_role(), Some(Role::Navigation));
        let mut info = Default::default();
        region.write_a11y_info(&mut info);
        assert_eq!(info.label(), Some("主导航"));

        for delta in [-1, 1] {
            let mut selected = navigation::SUBSCRIPTIONS;
            let mut seen = std::collections::BTreeSet::new();
            for _ in 0..navigation::PAGES.len() {
                assert!(seen.insert(selected));
                for (index, &label) in navigation::PAGES.iter().enumerate() {
                    let current = index == selected;
                    let row = sidebar_page_item(index, label, current).on_click(|_, _, _| {});
                    assert!(Element::id(&row).is_some());
                    assert_eq!(row.a11y_role(), Some(Role::Button));
                    let mut node = Default::default();
                    row.write_a11y_info(&mut node);
                    let expected = if current {
                        format!("{label}，当前页面")
                    } else {
                        label.to_owned()
                    };
                    assert_eq!(node.label(), Some(expected.as_str()));
                    assert!(node.supports_action(gpui::AccessibleAction::Click));
                }
                let arrow = if delta < 0 { "up" } else { "down" };
                assert_eq!(
                    navigation::key_action(arrow, false, false, true),
                    Some(navigation::KeyAction::StepPage(delta))
                );
                assert_eq!(navigation::key_action(arrow, false, false, false), None);
                selected = navigation::step(selected, delta);
            }
            assert_eq!(seen.len(), navigation::PAGES.len());
            assert_eq!(selected, navigation::SUBSCRIPTIONS);
        }
    }
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "qa-smoke")]
        {
            self.frames += 1;
            if self.frames == 1 {
                eprintln!("serylane-gpui: first frame");
            }
        }
        let p = self
            .theme_override
            .map(|mode| self.settings.temporary_palette(mode))
            .unwrap_or_else(|| self.settings.palette());
        // Fixture routes share the native shell, not the live library or host commands.
        let ink = if self.visible_theme() == ThemeMode::Purple {
            atlas::IRIS
        } else if p.text > 0x808080 {
            atlas::NIGHT
        } else {
            atlas::DAY
        };
        let mut p = p;
        p.bg = ink.canvas;
        p.text = ink.strong;
        p.panel = ink.rail;
        p.soft = ink.tint;
        p.muted = ink.quiet;
        p.line = ink.line;
        p.accent = ink.blue;
        p.success = ink.positive;
        let compact = navigation::compact(f32::from(window.viewport_size().width));
        let sidebar = sidebar_region()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_viewport.scroll)
            .gap_1()
            .p_3()
            .w(px(if compact { 124. } else { 210. }))
            .border_r_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.panel))
            .child(
                atlas::row()
                    .flex_shrink_0()
                    .px_1()
                    .py_2()
                    .gap_2()
                    .child(atlas::logo(if compact { 26. } else { 42. }))
                    .child(
                        atlas::col()
                            .child(atlas::bold(
                                "Serylane",
                                if compact { 13. } else { 18. },
                                ink.strong,
                            ))
                            .child(atlas::bold("ATLAS", 10., ink.blue)),
                    ),
            );
        let sidebar = sidebar.children(SIDEBAR_SECTIONS.into_iter().map(|(id, label, indices)| {
            let measurement = SidebarViewport {
                scroll: self.sidebar_viewport.scroll.clone(),
                layout: self.sidebar_viewport.layout.clone(),
            };
            let measured_indices = indices.clone();
            let measured = div().on_children_prepainted(move |children, window, _| {
                measurement.measure_section(measured_indices.clone(), window, &children);
            });
            sidebar_section(measured, &p, id, label).children(indices.map(|index| {
                let label = navigation::PAGES[index];
                sidebar_page_item(index, label, index == self.selected)
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .px(px(if compact { 5. } else { 12. }))
                    .py(px(8.))
                    .text_size(px(if compact { 12. } else { 14. }))
                    .child(atlas::icon(
                        atlas::Glyph::for_page(index),
                        if compact { 15. } else { 18. },
                        if index == self.selected {
                            ink.blue
                        } else {
                            ink.body
                        },
                    ))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(transparent_black())
                    .when(index == self.selected, |item| {
                        item.track_focus(&self.sidebar_focus)
                            .focus_visible(|style| style.border_color(rgb(p.accent)))
                            .bg(rgb(p.soft))
                            .text_color(rgb(p.accent))
                    })
                    .hover(|item| item.bg(rgb(p.soft)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.select_page(index);
                        view.sidebar_focus.focus(window, cx);
                        cx.notify();
                    }))
                    .child(label)
            }))
        }));
        #[cfg(feature = "subscription-owned-readback")]
        let caption = self.owned_readback.message();
        #[cfg(not(feature = "subscription-owned-readback"))]
        let caption = "GPUI 预览 · 合成数据";
        let panel = div()
            .id("current-page")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .overflow_y_scroll()
            .gap_4()
            .p_5()
            .when(
                compact && self.selected == navigation::SUBSCRIPTIONS,
                |el| el.gap_2().p_3(),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_size(px(23.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(navigation::PAGES[self.selected]),
                    )
                    .child(
                        div()
                            .id("theme-toggle")
                            .role(Role::Button)
                            .aria_label(if self.selected == SETTINGS_PAGE {
                                "暂存下一个主题"
                            } else {
                                "临时循环预览主题"
                            })
                            .aria_keyshortcuts("T")
                            .track_focus(&self.theme_focus)
                            .px_2()
                            .py_1()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(transparent_black())
                            .focus_visible(|style| style.border_color(rgb(p.accent)))
                            .bg(rgb(p.panel))
                            .text_color(rgb(p.accent))
                            .cursor_pointer()
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.toggle_preview_theme();
                                view.theme_focus.focus(window, cx);
                                cx.notify();
                            }))
                            .child(if self.selected == SETTINGS_PAGE {
                                "暂存下一个主题 · T".to_owned()
                            } else {
                                let mode = self
                                    .theme_override
                                    .unwrap_or_else(|| self.settings.saved_theme());
                                format!("临时主题：{} · T", mode_label(mode))
                            }),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(p.muted))
                    .id("page-caption")
                    .when(self.selected == navigation::SUBSCRIPTIONS, |el| {
                        el.role(Role::Status).aria_label(caption)
                    })
                    .child(if self.selected == navigation::SUBSCRIPTIONS {
                        caption
                    } else {
                        "GPUI 预览 · 合成数据 · Tab 切换焦点；侧栏用方向键切换页面"
                    }),
            );
        let config_visible = shows_configuration_fixture(self.selected);
        #[cfg(feature = "fixture-display")]
        let panel = panel.when(config_visible, |view| {
            configuration_review_region(view, &p)
                .track_focus(&self.configuration_focus)
                .track_scroll(&self.configuration_scroll)
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(p.muted))
                        .child("Tab 聚焦差异预览，↑ / ↓ 滚动，PageUp / PageDown 翻页。"),
                )
                .child(config_preview::render_panel(
                    &p,
                    &self.configuration_report,
                    self.configuration_filter,
                ))
        });
        div()
            .id("serylane-preview")
            .on_mouse_move(cx.listener(Self::drag_move))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::drag_end))
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    if v.drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .when(self.selected == navigation::SUBSCRIPTIONS, |el| {
                let mut font = gpui::font("Plus Jakarta Sans");
                font.fallbacks = Some(gpui::FontFallbacks::from_fonts(vec![
                    "MiSans".into(),
                    "Noto Sans CJK SC".into(),
                    "PingFang SC".into(),
                    "Microsoft YaHei".into(),
                ]));
                el.font(font)
            })
            .tab_group()
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .flex()
            .bg(rgb(p.bg))
            .text_color(rgb(p.text))
            .child(sidebar)
            .child(if self.selected == OVERVIEW_PAGE {
                panel.child(self.overview_workspace(&p, compact, cx))
            } else if self.selected == navigation::SUBSCRIPTIONS {
                #[cfg(feature = "subscription-owned-readback")]
                let count = self.owned_readback.row_count();
                #[cfg(not(feature = "subscription-owned-readback"))]
                let count = self.order.ids().len();
                let header = div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(format!("全部订阅  {count}")),
                    );
                #[cfg(feature = "subscription-owned-readback")]
                let header = header.child(self.refresh_control(&p, cx));
                let panel = panel
                    .child(subscription_landscape::card(self, &p, compact, window, cx))
                    .child(header.when(!cx.reduce_motion(), |el| {
                        el.child(
                            div()
                                .id("pause-landscape")
                                .role(Role::Button)
                                .cursor_pointer()
                                .text_sm()
                                .text_color(rgb(p.muted))
                                .child(if self.motion.stopped {
                                    "开启动效"
                                } else {
                                    "减少动效"
                                })
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.motion.stopped = !view.motion.stopped;
                                    view.motion.pause();
                                    cx.notify();
                                })),
                        )
                    }));

                #[cfg(not(feature = "subscription-owned-readback"))]
                let panel = panel.child(subscriptions::page(&p, compact, self, cx));
                #[cfg(feature = "subscription-owned-readback")]
                let panel = panel.child(subscriptions::owned_page(&p, compact, self, cx));
                panel
            } else if self.selected == SETTINGS_PAGE {
                let panel = panel.child(self.settings_controls(&p, cx));
                #[cfg(feature = "fixture-backup")]
                let panel = panel.child(self.backup_controls(&p, cx));
                #[cfg(feature = "fixture-app-update")]
                let panel = panel.child(self.app_update_controls(&p, cx));
                #[cfg(feature = "fixture-core-metadata")]
                let panel = panel.child(self.core_metadata_controls(&p, cx));
                panel
            } else if shows_rules_fixture(self.selected) {
                #[cfg(feature = "fixture-display")]
                let panel = panel.child(rules_preview::render(self, &p, cx));
                panel
            } else if config_visible {
                #[cfg(feature = "fixture-display")]
                let panel = div()
                    .id("configuration-filtered-layout")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .min_h(px(0.))
                    .child(panel)
                    .child(self.configuration_filter_controls(&p, cx));
                panel
            } else {
                panel.when(!config_visible, |view| {
                    view.child(
                        div()
                            .p_4()
                            .rounded(px(14.))
                            .bg(rgb(p.panel))
                            .child("此入口仅作导航预览；实际功能仍在现有 Serylane。"),
                    )
                })
            })
            .when_some(self.drag.as_ref(), |el, d| el.child(d.ghost(&p)))
    }
}

#[cfg(test)]
#[test]
fn rules_fixture_only_targets_rules_under_the_existing_opt_in() {
    let pages: Vec<_> = (0..navigation::PAGES.len())
        .filter(|&page| shows_rules_fixture(page))
        .map(|page| navigation::PAGES[page])
        .collect();
    if cfg!(feature = "fixture-display") {
        assert_eq!(pages, ["规则"]);
    } else {
        assert!(pages.is_empty());
    }
    assert!(!shows_rules_fixture(navigation::SUBSCRIPTIONS));
    assert!(!shows_rules_fixture(SETTINGS_PAGE));
    assert!(!shows_rules_fixture(usize::MAX));
    for page in 0..navigation::PAGES.len() {
        assert!(!(shows_configuration_fixture(page) && shows_rules_fixture(page)));
    }
}

#[cfg(test)]
#[test]
fn window_appearance_variants_map_to_the_two_follow_system_schemes() {
    for (appearance, scheme) in [
        (WindowAppearance::Light, Scheme::Light),
        (WindowAppearance::VibrantLight, Scheme::Light),
        (WindowAppearance::Dark, Scheme::Dark),
        (WindowAppearance::VibrantDark, Scheme::Dark),
    ] {
        assert_eq!(window_scheme(appearance), scheme);
    }
}

fn open_failed(error: impl std::fmt::Display) -> ! {
    eprintln!("serylane-gpui: window failed: {error:#}");
    // AppKit terminate: exits successfully even if startup failed. No window exists.
    std::process::exit(1);
}

// Exercise the real window's event dispatch, without injecting system input.
#[cfg(feature = "qa-smoke")]
fn smoke(handle: gpui::WindowHandle<Preview>, visible: bool, cx: &mut App) {
    let window = gpui::AnyWindowHandle::from(handle);
    cx.spawn(async move |cx| {
        let delay = std::time::Duration::from_millis(800);
        let mut previous = 0;
        for key in ["down", "t"] {
            cx.background_executor().timer(delay).await;
            window
                .update(cx, |root, window, cx| {
                    let preview = root.downcast::<Preview>().ok().unwrap();
                    let frames = preview.read(cx).frames;
                    assert!(frames > previous, "missing render before {key}");
                    previous = frames;
                    assert!(window.viewport_size().width > px(0.));
                    window.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
                    if visible {
                        eprintln!("serylane-gpui: visibility {:?}", window.visibility());
                        window.on_next_frame(move |window, _| {
                            if window.is_visible() {
                                eprintln!("serylane-gpui: visible frame after {key}");
                            }
                        });
                    } else {
                        // An occluded window may receive no OS frame callbacks.
                        window.refresh();
                        window.draw(cx).clear(cx);
                        eprintln!("serylane-gpui: frame after {key}");
                    }
                })
                .unwrap();
        }
        cx.background_executor().timer(delay).await;
        window
            .update(cx, |root, window, cx| {
                let preview = root.downcast::<Preview>().ok().unwrap();
                let view = preview.read(cx);
                assert_eq!(
                    view.selected,
                    navigation::step(navigation::SUBSCRIPTIONS, 1)
                );
                assert!(view.theme_override.is_some());
                assert!(view.frames > previous, "missing render after theme change");
                eprintln!("serylane-gpui: rendered {} frames", view.frames);
                eprintln!("serylane-gpui: navigation and theme passed");
                window.remove_window();
            })
            .unwrap();
    })
    .detach();
}

mod atlas;
mod dashboard;
fn main() {
    dashboard::dispatch();
    gpui_platform::application().run(|cx: &mut App| {
        cx.set_quit_mode(gpui::QuitMode::LastWindowClosed);
        #[cfg(feature = "qa-smoke")]
        let mode = std::env::args_os().nth(1);
        #[cfg(feature = "qa-smoke")]
        let visible = mode.as_deref() == Some("--visible-smoke".as_ref());
        #[cfg(feature = "qa-smoke")]
        let check = visible || mode.as_deref() == Some("--smoke".as_ref());
        let bounds = Bounds::centered(None, size(px(1040.), px(680.)), cx);
        #[cfg(not(feature = "qa-smoke"))]
        let opening = open_preview(cx, bounds);
        #[cfg(feature = "qa-smoke")]
        let opening = if mode.as_deref() == Some("--simulate-open-error".as_ref()) {
            gpui::Task::ready(Err(std::io::Error::other("injected").into()))
        } else {
            open_preview(cx, bounds)
        };
        cx.spawn(async move |cx| {
            let result = opening.await;
            cx.update(|cx| match result {
                #[cfg(feature = "qa-smoke")]
                Ok(handle) if check => {
                    #[cfg(target_os = "linux")]
                    eprintln!("serylane-gpui: compositor {}", cx.compositor_name());
                    smoke(handle, visible, cx);
                }
                Ok(_) => cx.activate(true),
                Err(error) => open_failed(error),
            });
        })
        .detach();
    });
}

fn open_preview(
    cx: &mut App,
    bounds: Bounds<Pixels>,
) -> gpui::Task<gpui::Result<gpui::WindowHandle<Preview>>> {
    cx.open_window(
        WindowOptions {
            app_id: Some("com.cmmuu.serylane.gpui.preview".into()),
            icon: atlas::window_icon(),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some(atlas::WINDOW_TITLE.into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        },
        |window, cx| {
            let sidebar_focus = cx.focus_handle().tab_index(0).tab_stop(true);
            let theme_focus = cx.focus_handle().tab_index(1).tab_stop(true);
            #[cfg(feature = "fixture-display")]
            let rules_focus = std::array::from_fn(|index| {
                cx.focus_handle()
                    .tab_index(2 + index as isize)
                    .tab_stop(true)
            });
            #[cfg(feature = "fixture-display")]
            let configuration_focus = cx.focus_handle().tab_index(2).tab_stop(true);
            #[cfg(feature = "fixture-display")]
            let configuration_filter_focus = std::array::from_fn(|index| {
                cx.focus_handle()
                    .tab_index(3 + index as isize)
                    .tab_stop(true)
            });
            #[cfg(not(feature = "subscription-owned-readback"))]
            let order_focus = cx.focus_handle().tab_index(2).tab_stop(true);
            #[cfg(feature = "subscription-owned-readback")]
            let refresh_focus = cx.focus_handle().tab_index(2).tab_stop(true);
            #[cfg(feature = "subscription-owned-readback")]
            let order_focus = cx.focus_handle().tab_index(3).tab_stop(true);
            let settings_focus = std::array::from_fn(|index| {
                cx.focus_handle()
                    .tab_index(3 + index as isize)
                    .tab_stop(true)
            });
            #[cfg(feature = "fixture-backup")]
            let backup_focus = std::array::from_fn(|index| {
                cx.focus_handle()
                    .tab_index(3 + BUTTONS.len() as isize + index as isize)
                    .tab_stop(true)
            });
            #[cfg(feature = "fixture-app-update")]
            let app_update_focus = {
                let start = 3 + BUTTONS.len() as isize;
                #[cfg(feature = "fixture-backup")]
                let start = start + backup_preview::BUTTONS.len() as isize;
                std::array::from_fn(|index| {
                    cx.focus_handle()
                        .tab_index(start + index as isize)
                        .tab_stop(true)
                })
            };
            #[cfg(feature = "fixture-core-metadata")]
            let core_metadata_focus = {
                let start = 3 + BUTTONS.len() as isize;
                #[cfg(feature = "fixture-backup")]
                let start = start + backup_preview::BUTTONS.len() as isize;
                #[cfg(feature = "fixture-app-update")]
                let start = start + app_update_preview::Scenario::ALL.len() as isize;
                std::array::from_fn(|index| {
                    cx.focus_handle()
                        .tab_index(start + index as isize)
                        .tab_stop(true)
                })
            };
            sidebar_focus.focus(window, cx);
            cx.new(|cx: &mut Context<Preview>| {
                let settings =
                    FixtureSettings::for_window_scheme(window_scheme(window.appearance()));
                let appearance_subscription =
                    cx.observe_window_appearance(window, |view, window, cx| {
                        if view
                            .settings
                            .observe_window_scheme(window_scheme(window.appearance()))
                            && view.visible_theme() == ThemeMode::System
                        {
                            cx.notify();
                        }
                    });
                Preview {
                    motion: Default::default(),
                    drag: None,
                    edge_pending: false,
                    #[cfg(feature = "subscription-owned-readback")]
                    owned_scroll: ScrollHandle::new(),
                    _visibility: cx.observe_window_visibility(window, |view, _, _, cx| {
                        view.drag = None;
                        view.motion.pause();
                        cx.notify();
                    }),
                    _activation: cx.observe_window_activation(window, |view, _, cx| {
                        view.drag = None;
                        view.motion.pause();
                        cx.notify();
                    }),
                    sidebar_focus,
                    sidebar_viewport: SidebarViewport::default(),
                    #[cfg(feature = "fixture-display")]
                    rules: rules_preview::RulesPreview::default(),
                    #[cfg(feature = "fixture-display")]
                    rules_focus,
                    theme_focus,
                    order_focus,
                    #[cfg(feature = "fixture-display")]
                    configuration_focus,
                    #[cfg(feature = "fixture-display")]
                    configuration_scroll: ScrollHandle::new(),
                    #[cfg(feature = "fixture-display")]
                    configuration_filter_focus,
                    #[cfg(feature = "fixture-display")]
                    configuration_filter: config_preview::ChangeFilter::default(),
                    #[cfg(feature = "fixture-display")]
                    configuration_report: config_preview::page(
                        &config_preview::review_fixture(config_preview::FixtureCase::Ready),
                    ),
                    #[cfg(not(feature = "subscription-owned-readback"))]
                    order: FixtureOrder::preview_session(),
                    #[cfg(feature = "subscription-owned-readback")]
                    owned_readback: Interaction::new(),
                    #[cfg(feature = "subscription-owned-readback")]
                    refresh_focus,
                    selected: navigation::SUBSCRIPTIONS,
                    settings_focus,
                    settings,
                    _appearance_subscription: appearance_subscription,
                    #[cfg(feature = "fixture-backup")]
                    backup: backup_preview::BackupPreview::default(),
                    #[cfg(feature = "fixture-backup")]
                    backup_focus,
                    #[cfg(feature = "fixture-app-update")]
                    app_update_scenario: app_update_preview::Scenario::default(),
                    #[cfg(feature = "fixture-app-update")]
                    app_update_focus,
                    #[cfg(feature = "fixture-core-metadata")]
                    core_metadata: core_metadata_preview::CorePreview::default(),
                    #[cfg(feature = "fixture-core-metadata")]
                    core_metadata_focus,
                    theme_override: None,
                    #[cfg(feature = "qa-smoke")]
                    frames: 0,
                }
            })
        },
    )
}

const OVERVIEW_PAGE: usize = 0;

// Configuration remains at its original keyboard index. It is an everyday
// workbench entry, while the related policy tools have their own section.
const SIDEBAR_SECTIONS: [(&str, &str, std::ops::Range<usize>); 4] = [
    ("nav-workbench", "工作台", 0..3),
    ("nav-policy", "配置与策略", 3..7),
    ("nav-status", "状态与诊断", 7..10),
    ("nav-preferences", "偏好", 10..11),
];

fn sidebar_section(
    element: gpui::Div,
    p: &theme::Palette,
    id: &'static str,
    label: &'static str,
) -> gpui::Stateful<gpui::Div> {
    element
        .id(id)
        .role(Role::Group)
        .aria_label(label)
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap_1()
        .pt_1()
        .child(
            div().flex_shrink_0().px_2().text_sm().text_color(rgb(p.muted)).child(label),
        )
}

#[derive(Default)]
struct SidebarViewport {
    scroll: ScrollHandle,
    layout: Rc<Cell<Option<SidebarLayout>>>,
}

#[derive(Clone, Copy, PartialEq)]
struct SidebarLayoutStamp {
    window: Size<Pixels>,
    scale: u32,
    viewport: Bounds<Pixels>,
    travel: Pixels,
}

#[derive(Clone, Copy)]
struct SidebarLayout {
    stamp: SidebarLayoutStamp,
    rows: [Option<(Pixels, Pixels)>; navigation::PAGES.len()],
    measured: usize,
}

impl SidebarLayout {
    // Section zero begins each prepaint pass; later sections cannot reuse
    // old rows. The first child of each group is its caption, not a row.
    fn measure(
        previous: Option<Self>,
        stamp: SidebarLayoutStamp,
        indices: std::ops::Range<usize>,
        children: &[Bounds<Pixels>],
        painted_offset: Pixels,
    ) -> Option<Self> {
        let mut layout = if indices.start == 0 {
            Self {
                stamp,
                rows: [None; navigation::PAGES.len()],
                measured: 0,
            }
        } else {
            previous?
        };
        if layout.stamp != stamp
            || layout.measured != indices.start
            || indices.end > layout.rows.len()
            || indices.is_empty()
            || children.len() != 1 + indices.len()
        {
            return None;
        }
        layout.measured = indices.end;
        for (index, row) in indices.zip(&children[1..]) {
            if row.size.height <= px(0.) {
                return None;
            }
            // GPUI provides measured window coordinates, including the
            // sidebar's scroll offset. Normalize to unscrolled sidebar space.
            let origin = stamp.viewport.top() + painted_offset;
            layout.rows[index] = Some((row.top() - origin, row.bottom() - origin));
        }
        Some(layout)
    }

    fn reveal_offset(
        &self,
        stamp: SidebarLayoutStamp,
        index: usize,
        offset: Pixels,
        painted_offset: Pixels,
    ) -> Option<Pixels> {
        if self.stamp != stamp
            || self.measured != self.rows.len()
            || stamp.viewport.size.height <= px(0.)
            || stamp.travel <= px(0.)
        {
            return None;
        }
        let (top, bottom) = self.rows.get(index).copied().flatten()?;
        let (visible_top, visible_bottom) = (top + painted_offset, bottom + painted_offset);
        let height = stamp.viewport.size.height;
        let delta = if visible_top < px(0.) || bottom - top > height {
            // If one row exceeds the clipped window, reveal its start.
            -visible_top
        } else if visible_bottom > height {
            height - visible_bottom
        } else {
            return None;
        };
        let next = (offset + delta).clamp(-stamp.travel, px(0.));
        (next != offset).then_some(next)
    }
}

impl SidebarViewport {
    fn stamp(&self, window: &Window) -> SidebarLayoutStamp {
        SidebarLayoutStamp {
            window: window.viewport_size(),
            scale: window.scale_factor().to_bits(),
            viewport: self.scroll.bounds(),
            travel: self.scroll.max_offset().y,
        }
    }

    fn measure_section(
        &self,
        indices: std::ops::Range<usize>,
        window: &Window,
        bounds: &[Bounds<Pixels>],
    ) {
        self.layout.set(SidebarLayout::measure(
            self.layout.get(),
            self.stamp(window),
            indices,
            bounds,
            window.pixel_snap_point(self.scroll.offset()).y,
        ));
    }

    fn reveal(&self, index: usize, window: &Window) -> bool {
        let Some(layout) = self.layout.get() else {
            return false;
        };
        let mut offset = self.scroll.offset();
        let painted_offset = window.pixel_snap_point(offset).y;
        let Some(y) = layout.reveal_offset(self.stamp(window), index, offset.y, painted_offset) else {
            return false;
        };
        offset.y = y;
        self.scroll.set_offset(offset);
        true
    }
}

fn reveal_after_sidebar_key(
    action: &navigation::KeyAction,
    previously_focused: bool,
    now_focused: bool,
) -> bool {
    now_focused
        && match action {
            navigation::KeyAction::StepPage(_) => previously_focused,
            navigation::KeyAction::NextFocus | navigation::KeyAction::PreviousFocus => {
                !previously_focused
            }
            navigation::KeyAction::ToggleTheme => false,
        }
}

#[cfg(test)]
mod short_sidebar_tests {
    use super::*;
    use gpui::{bounds, point};

    fn geometry(width: f32, height: f32, scale: f32) -> SidebarLayoutStamp {
        SidebarLayoutStamp {
            window: size(px(width + 590.), px(height)),
            scale: scale.to_bits(),
            viewport: bounds(point(px(3.), px(12.)), size(px(width), px(height))),
            travel: px(360.),
        }
    }

    fn measure(
        stamp: SidebarLayoutStamp,
        painted_offset: f32,
    ) -> SidebarLayout {
        let mut state = None;
        for (_, _, group) in SIDEBAR_SECTIONS {
            let from_top = |top: f32, height| {
                bounds(
                    point(px(8.), stamp.viewport.top() + px(top + painted_offset)),
                    size(stamp.viewport.size.width - px(16.), px(height)),
                )
            };
            let children = std::iter::once(from_top(13., 9.))
                .chain(group.clone().map(|index| {
                    let top = 23. + index as f32 * 33. + (index / 3) as f32 * 12.;
                    from_top(top, if index % 2 == 0 { 26. } else { 31. })
                }))
                .collect::<Vec<_>>();
            state = SidebarLayout::measure(state, stamp, group, &children, px(painted_offset));
        }
        state.expect("every real group supplied its caption and all rows")
    }

    #[test]
    fn short_sidebar_arrow_reveals_exact_row_using_the_smallest_scroll() {
        for width in [118., 196.] {
            let stamp = geometry(width, 120., 1.);
            let action = navigation::key_action("down", false, false, true).unwrap();
            assert!(reveal_after_sidebar_key(&action, true, true));
            let navigation::KeyAction::StepPage(delta) = action else {
                panic!("existing route navigation must handle the arrow");
            };
            let target = navigation::step(navigation::SUBSCRIPTIONS, delta);
            assert_eq!(navigation::PAGES[target], "AI 代理");
            let layout = measure(stamp, 0.);
            // AI row is [134, 165]; not its group border or caption.
            assert_eq!(layout.reveal_offset(stamp, target, px(0.), px(0.)), Some(px(-45.)));
            // A wheel movement after measuring is honored rather than reset.
            assert_eq!(layout.reveal_offset(stamp, target, px(-62.), px(-62.)), None);
            assert_eq!(layout.reveal_offset(stamp, target, px(-30.), px(-30.)), Some(px(-45.)));
            assert_eq!(layout.reveal_offset(stamp, target, px(-154.), px(-154.)), Some(px(-134.)));
        }
    }

    #[test]
    fn short_sidebar_reveals_on_tab_return_but_not_while_departing_or_changing_theme() {
        let stamp = geometry(118., 96., 1.5);
        let selected = navigation::PAGES.len() - 1;
        let layout = measure(stamp, -42.);
        for shift in [false, true] {
            let tab = navigation::key_action("tab", shift, false, false).unwrap();
            assert!(reveal_after_sidebar_key(&tab, false, true));
            assert!(!reveal_after_sidebar_key(&tab, true, false));
            assert!(!reveal_after_sidebar_key(&tab, true, true));
            // Settings row [389, 415] remains the target after a manual wheel.
            assert_eq!(layout.reveal_offset(stamp, selected, px(-30.), px(-30.)), Some(px(-319.)));
            assert_eq!(layout.reveal_offset(stamp, selected, px(-325.), px(-325.)), None);
        }
        assert!(!reveal_after_sidebar_key(&navigation::KeyAction::ToggleTheme, true, true));
        assert_eq!(navigation::key_action("down", false, false, false), None);
    }

    #[test]
    fn short_sidebar_fails_closed_for_stale_or_partial_geometry_and_clamps_tiny_windows() {
        let stamp = geometry(118., 20., 1.);
        let layout = measure(stamp, 0.);
        assert_eq!(layout.reveal_offset(stamp, 1, px(0.), px(0.)), Some(px(-56.)));
        assert_eq!(layout.reveal_offset(stamp, 10, px(0.), px(0.)), Some(px(-360.)));
        assert_eq!(layout.reveal_offset(geometry(196., 20., 1.), 1, px(0.), px(0.)), None);
        assert_eq!(layout.reveal_offset(geometry(118., 32., 1.), 1, px(0.), px(0.)), None);
        assert_eq!(layout.reveal_offset(geometry(118., 20., 2.), 1, px(0.), px(0.)), None);
        assert_eq!(layout.reveal_offset(stamp, 11, px(0.), px(0.)), None);
        assert!(SidebarLayout::measure(Some(layout), stamp, 0..3, &[], px(0.)).is_none());
        let child = bounds(point(px(8.), px(24.)), size(px(100.), px(30.)));
        let first = SidebarLayout::measure(None, stamp, 0..3, &[child; 4], px(0.)).unwrap();
        assert_eq!(first.reveal_offset(stamp, 1, px(0.), px(0.)), None);
        assert!(SidebarLayout::measure(Some(first), stamp, 7..10, &[child; 4], px(0.)).is_none());
    }
}

fn overview_subscriptions_destination(page: usize) -> Option<usize> {
    (page == OVERVIEW_PAGE).then_some(navigation::SUBSCRIPTIONS)
}

fn overview_subscriptions_button() -> gpui::Stateful<gpui::Div> {
    div()
        .id("overview-open-subscription-fixtures")
        .role(Role::Button)
        .aria_label("打开订阅样例")
        .aria_description("查看现有合成订阅面板，不联网或切换当前配置")
}

impl Preview {
    fn subscription_workbench(&self) -> subscriptions::WorkbenchSummary {
        #[cfg(not(feature = "subscription-owned-readback"))]
        return subscriptions::order_workbench_summary(&self.order);
        #[cfg(feature = "subscription-owned-readback")]
        subscriptions::owned_workbench_summary(&self.owned_readback)
    }

    fn overview_workspace(
        &self,
        p: &theme::Palette,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(subscriptions::workbench_card(p, compact, &self.subscription_workbench()))
            .child(
                overview_subscriptions_button()
                    // This focus handle is otherwise absent on Overview.
                    // Existing sidebar/theme order stays intact on all pages.
                    .track_focus(&self.order_focus)
                    .focus_visible(|style| style.border_color(rgb(p.accent)))
                    .border_1()
                    .border_color(rgb(p.line))
                    .rounded(px(9.))
                    .bg(rgb(p.soft))
                    .text_color(rgb(p.accent))
                    .p_2()
                    .cursor_pointer()
                    .on_click(cx.listener(|view, _, window, cx| {
                        if let Some(next) = overview_subscriptions_destination(view.selected) {
                            view.select_page(next);
                            view.sidebar_focus.focus(window, cx);
                            view.sidebar_viewport.reveal(next, window);
                            cx.notify();
                        }
                    }))
                    .child("打开订阅样例"),
            )
    }
}

#[cfg(test)]
mod workbench_route_tests {
    use super::*;
    use gpui::Element;

    #[test]
    fn section_rows_keep_exact_original_arrow_order_and_non_action_labels() {
        let mut flat = Vec::new();
        let p = theme::Theme::Light.colors();
        assert_eq!(navigation::PAGES[OVERVIEW_PAGE], "概览");
        for (id, label, rows) in SIDEBAR_SECTIONS {
            let group = sidebar_section(div(), &p, id, label);
            assert_eq!(group.a11y_role(), Some(Role::Group));
            let mut info = Default::default();
            group.write_a11y_info(&mut info);
            assert_eq!(info.label(), Some(label));
            assert!(!info.supports_action(gpui::AccessibleAction::Click));
            flat.extend(rows);
        }
        assert_eq!(flat, (0..navigation::PAGES.len()).collect::<Vec<_>>());
        for i in flat {
            assert_eq!(navigation::step(i, 1), (i + 1) % navigation::PAGES.len());
        }
    }

    #[test]
    fn overview_action_only_opens_the_existing_fixture_route() {
        let button = overview_subscriptions_button().on_click(|_, _, _| {});
        let mut info = Default::default();
        button.write_a11y_info(&mut info);
        assert_eq!(button.a11y_role(), Some(Role::Button));
        assert_eq!(info.label(), Some("打开订阅样例"));
        assert!(info.supports_action(gpui::AccessibleAction::Click));
        assert_eq!(overview_subscriptions_destination(OVERVIEW_PAGE), Some(navigation::SUBSCRIPTIONS));
        for other in 1..=navigation::PAGES.len() {
            assert_eq!(overview_subscriptions_destination(other), None);
        }
    }
}
