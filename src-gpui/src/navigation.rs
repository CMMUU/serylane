pub const PAGES: [&str; 11] = [
    "概览",
    "配置",
    "订阅",
    "AI 代理",
    "自选节点",
    "路由",
    "规则",
    "连接",
    "日志",
    "诊断",
    "设置",
];

pub const SUBSCRIPTIONS: usize = 2;

#[derive(Debug, PartialEq, Eq)]
pub enum KeyAction {
    NextFocus,
    PreviousFocus,
    StepPage(isize),
    ToggleTheme,
}

pub fn key_action(key: &str, shift: bool, held: bool, sidebar_focused: bool) -> Option<KeyAction> {
    match (key, shift) {
        ("tab", false) => Some(KeyAction::NextFocus),
        ("tab", true) => Some(KeyAction::PreviousFocus),
        ("up" | "left", false) if sidebar_focused => Some(KeyAction::StepPage(-1)),
        ("down" | "right", false) if sidebar_focused => Some(KeyAction::StepPage(1)),
        ("t", false) if !held => Some(KeyAction::ToggleTheme),
        // Let GPUI deliver plain Enter and Space to the focused control's click handler.
        _ => None,
    }
}

pub fn step(index: usize, delta: isize) -> usize {
    (index as isize + delta).rem_euclid(PAGES.len() as isize) as usize
}

pub fn compact(width: f32) -> bool {
    width < 800.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_moves_focus_in_both_directions_from_either_control() {
        for sidebar_focused in [true, false] {
            assert_eq!(
                key_action("tab", false, false, sidebar_focused),
                Some(KeyAction::NextFocus)
            );
            assert_eq!(
                key_action("tab", true, false, sidebar_focused),
                Some(KeyAction::PreviousFocus)
            );
        }
    }

    #[test]
    fn arrows_only_change_pages_from_the_sidebar() {
        assert_eq!(
            key_action("up", false, false, true),
            Some(KeyAction::StepPage(-1))
        );
        assert_eq!(
            key_action("right", false, false, true),
            Some(KeyAction::StepPage(1))
        );
        assert_eq!(key_action("down", false, false, false), None);
        assert_eq!(key_action("left", true, false, true), None);
    }

    #[test]
    fn theme_shortcut_does_not_repeat_or_intercept_button_activation() {
        assert_eq!(
            key_action("t", false, false, false),
            Some(KeyAction::ToggleTheme)
        );
        assert_eq!(key_action("t", false, true, true), None);
        assert_eq!(key_action("enter", false, false, false), None);
        assert_eq!(key_action("space", false, false, false), None);
    }

    #[test]
    fn navigation_wraps_in_both_directions() {
        assert_eq!(step(0, -1), PAGES.len() - 1);
        assert_eq!(step(PAGES.len() - 1, 1), 0);
        assert_eq!(step(SUBSCRIPTIONS, 1), 3);
    }
    #[test]
    fn viewport_boundary_is_stable() {
        assert!(compact(799.0));
        assert!(!compact(800.0));
    }
}
