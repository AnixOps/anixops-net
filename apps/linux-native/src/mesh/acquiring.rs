//! 「正在取得虚拟地址」的提示条：标题与原因来自共享层的 `view.address_acquiring`，按钮「网络设置」只在需要用户指定网段时出现。
use client_view::mesh_address;

use super::*;

/// The banner of a device that has no virtual address yet, or `None` once it has one (or the snapshot says nothing).
/// The reason is the line under the title; with an unknown reason only the title shows.
pub(super) fn notice(words: &Words, snapshot: &Value) -> Option<NoticeShown> {
    let view = mesh_address::acquiring(snapshot);
    let title = view["id"].as_str()?;
    Some(NoticeShown {
        key: "mesh.acquiring".to_owned(),
        text: words.get(title),
        detail: view["reasonId"].as_str().map(|reason| words.get(reason)),
        action: (view["action"] == "network_settings").then_some(NoticeAction::Range),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(reason: Value) -> Value {
        json!({"self": {"addressAcquisition": {"state": "acquiring", "reason": reason}}})
    }

    #[test]
    fn a_missing_range_says_why_and_offers_the_settings() {
        let words = Words(Language::Chinese);
        let shown = notice(&words, &snapshot(json!("need_range"))).unwrap();
        assert_eq!(shown.text, words.get("mesh.joining.assigning_address"));
        assert_eq!(shown.detail, Some(words.get("mesh.acquire.need_range")));
        assert_eq!(shown.action, Some(NoticeAction::Range));
        assert_eq!(
            NoticeAction::Range.label_id(),
            "mesh.action.network_settings"
        );
    }

    #[test]
    fn a_wait_that_needs_no_user_has_no_button_and_an_unknown_reason_only_the_title() {
        let words = Words(Language::English);
        let sync = notice(&words, &snapshot(json!("initial_sync"))).unwrap();
        assert_eq!(sync.action, None);
        assert_eq!(sync.detail, Some(words.get("mesh.acquire.initial_sync")));
        let unknown = notice(&words, &snapshot(json!("later"))).unwrap();
        assert_eq!((unknown.detail, unknown.action), (None, None));
    }

    #[test]
    fn the_demo_network_waits_for_a_range() {
        let status = demo::status(Language::English, Some("acquiring"));
        let words = Words(Language::English);
        let shown = notice(&words, &status).unwrap();
        assert_eq!(shown.detail, Some(words.get("mesh.acquire.need_range")));
        assert_eq!(shown.action, Some(NoticeAction::Range));
        assert!(notice(&words, &demo::status(Language::English, None)).is_none());
        assert!(notice(&words, &demo::status(Language::English, Some("joining"))).is_none());
    }

    #[test]
    fn nothing_is_shown_once_the_address_is_there() {
        let words = Words(Language::English);
        assert!(notice(&words, &json!({})).is_none());
        let ready = json!({"self": {"addressAcquisition": {"state": "ready"}}});
        assert!(notice(&words, &ready).is_none());
    }
}
