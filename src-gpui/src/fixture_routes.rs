// SPDX-License-Identifier: GPL-3.0-only
//! Route fixture content without changing navigation or the default selection.
use super::navigation;

pub const SETTINGS_PAGE: usize = navigation::PAGES.len() - 1;

pub fn shows_configuration_fixture(page: usize) -> bool {
    cfg!(feature = "fixture-display") && navigation::PAGES.get(page) == Some(&"配置")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_toggle_targets_only_existing_config_item() {
        let pages: Vec<_> = (0..navigation::PAGES.len())
            .filter(|&p| shows_configuration_fixture(p))
            .map(|p| navigation::PAGES[p])
            .collect();
        if cfg!(feature = "fixture-display") {
            assert_eq!(pages, ["配置"]);
        } else {
            assert!(pages.is_empty());
        }
        assert!(!shows_configuration_fixture(usize::MAX));
    }

    #[test]
    fn settings_and_subscription_routes_stay_disjoint_from_config_fixture() {
        assert_eq!(navigation::PAGES[SETTINGS_PAGE], "设置");
        assert_eq!(navigation::PAGES[navigation::SUBSCRIPTIONS], "订阅");
        assert!(!shows_configuration_fixture(SETTINGS_PAGE));
        assert!(!shows_configuration_fixture(navigation::SUBSCRIPTIONS));
        assert_eq!(navigation::step(SETTINGS_PAGE, 1), 0);
        assert_eq!(navigation::step(0, -1), SETTINGS_PAGE);
    }
}
