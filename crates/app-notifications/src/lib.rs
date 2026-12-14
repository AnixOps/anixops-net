//! System notifications of the desktop and Android clients, as on iOS (`AppNotifications.swift`,
//! `NotificationSettings`): what plugin scripts post (`$notification.post`, read from the engine with
//! `{"cmd":"script_notifications"}`), an unexpected disconnect and a failed subscription update. Each kind has
//! its own switch, all on by default. The texts follow the interface language, which the window passes in.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Script notifications posted per read; the rest of a burst is dropped, as on iOS.
pub const SCRIPT_NOTICES_PER_READ: usize = 8;

fn on() -> bool {
    true
}

/// The three switches and the language of the texts, in the interface's `NotificationSettings` shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default = "on")]
    pub scripts: bool,
    #[serde(default = "on")]
    pub connection: bool,
    #[serde(default = "on")]
    pub subscriptions: bool,
    /// `zh`, `zh-Hant` or `en`.
    #[serde(default)]
    pub language: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scripts: true,
            connection: true,
            subscriptions: true,
            language: String::new(),
        }
    }
}

impl Settings {
    /// The saved settings; all on when the file is missing or unreadable.
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec(self).map_err(io::Error::other)?;
        fs::write(path, bytes)
    }

    /// The connection notice when the engine stopped without the user disconnecting; `recovering` when the
    /// client starts it again by itself.
    pub fn disconnected(&self, recovering: bool) -> Option<Notice> {
        if !self.connection {
            return None;
        }
        let (title, body) = match (self.language(), recovering) {
            (Language::English, false) => (
                "Disconnected",
                "The connection stopped unexpectedly. Open AnixOps Net to connect again.",
            ),
            (Language::English, true) => (
                "Disconnected",
                "The connection stopped unexpectedly; reconnecting.",
            ),
            (Language::Traditional, false) => {
                ("連線已中斷", "連線意外中斷，打開 AnixOps Net 重新連線。")
            }
            (Language::Traditional, true) => ("連線已中斷", "連線意外中斷，正在重新連線。"),
            (Language::Simplified, false) => {
                ("连接已断开", "连接意外断开，打开 AnixOps Net 重新连接。")
            }
            (Language::Simplified, true) => ("连接已断开", "连接意外断开，正在重新连接。"),
        };
        Some(Notice::new(NoticeKind::Connection, title, body))
    }

    /// The notice when the Wi-Fi rules could not connect by themselves (`error` says why). Under the connection
    /// switch, as the disconnect notice.
    pub fn on_demand_failed(&self, error: &str) -> Option<Notice> {
        if !self.connection {
            return None;
        }
        let (title, lead) = match self.language() {
            Language::English => (
                "Wi-Fi rules could not connect",
                "Open AnixOps Net to connect. The system or battery settings may stop the app in the background",
            ),
            Language::Traditional => (
                "Wi-Fi 規則未能連線",
                "打開 AnixOps Net 連線。系統或省電設定可能會在背景停止本應用",
            ),
            Language::Simplified => (
                "Wi-Fi 规则未能连接",
                "打开 AnixOps Net 连接。系统或省电设置可能会在后台停止本应用",
            ),
        };
        let error: String = error.chars().take(200).collect();
        Some(Notice::new(
            NoticeKind::Connection,
            title,
            &format!("{lead} ({error})"),
        ))
    }

    /// The Wi-Fi rules stopped trying to connect on this network after `failures` failed connects in a row, the
    /// last with `error`; a new network, or a connect by hand, starts over.
    pub fn on_demand_stopped(&self, error: &str, failures: u32) -> Option<Notice> {
        if !self.connection {
            return None;
        }
        let (title, lead) = match self.language() {
            Language::English => (
                "Stopped reconnecting".to_string(),
                format!("{failures} connection attempts in a row failed. Open AnixOps Net to retry or switch to another node"),
            ),
            Language::Traditional => (
                "已停止自動重新連線".to_string(),
                format!("連續 {failures} 次沒有連上。打開 AnixOps Net 重試或換一個節點"),
            ),
            Language::Simplified => (
                "已停止自动重连".to_string(),
                format!("连续 {failures} 次没有连上。打开 AnixOps Net 重试或换一个节点"),
            ),
        };
        let error: String = error.chars().take(200).collect();
        Some(Notice::new(
            NoticeKind::Connection,
            &title,
            &format!("{lead} ({error})"),
        ))
    }

    /// The notice when the window found, as it started, the system proxy of a session that did not end properly
    /// (a crash, the process ended, a sign-out or shutdown while connected) and put the user's own settings back.
    /// Shown whatever the switches: the user's network settings changed.
    pub fn proxy_restored_after_unclean_exit(&self) -> Notice {
        let (title, body) = match self.language() {
            Language::English => (
                "Network settings restored",
                "AnixOps Net did not quit properly last time. The system proxy it had set was turned back to your own settings.",
            ),
            Language::Traditional => (
                "網路設定已還原",
                "AnixOps Net 上次未正常結束，已把它設定的系統代理還原為你原來的設定。",
            ),
            Language::Simplified => (
                "网络设置已恢复",
                "AnixOps Net 上次未正常退出，已把它设置的系统代理恢复为你原来的设置。",
            ),
        };
        Notice::new(NoticeKind::Connection, title, body)
    }

    /// The notice when the service found the machine's WinHTTP proxy (what services and games read) left by an
    /// earlier client at the local address `from` and put it back to what the earlier client recorded. Shown
    /// whatever the switches: the machine's network settings changed.
    pub fn winhttp_restored(&self, from: &str) -> Notice {
        let (title, body) = match self.language() {
            Language::English => (
                "Network settings restored",
                format!("The system-wide (WinHTTP) proxy {from}, left by an earlier AnixOps Net, was put back to its previous setting. Programs that read it, such as games, can connect again."),
            ),
            Language::Traditional => (
                "網路設定已還原",
                format!("舊版 AnixOps Net 遺留的系統層級（WinHTTP）代理 {from} 已還原為原來的設定，遊戲等讀取它的程式可以重新連線。"),
            ),
            Language::Simplified => (
                "网络设置已恢复",
                format!("旧版 AnixOps Net 遗留的系统级（WinHTTP）代理 {from} 已恢复为原来的设置，游戏等读取它的程序可以重新联网。"),
            ),
        };
        Notice::new(NoticeKind::Connection, title, &body)
    }

    /// The notice when the service found the machine's WinHTTP proxy pointing at the local address `from`, where
    /// nothing listens, and set it to direct. Shown whatever the switches.
    pub fn winhttp_reset(&self, from: &str) -> Notice {
        let (title, body) = match self.language() {
            Language::English => (
                "Network settings restored",
                format!("The system-wide (WinHTTP) proxy pointed at {from}, where nothing is listening, so programs that read it, such as games, could not connect. It was set back to direct."),
            ),
            Language::Traditional => (
                "網路設定已還原",
                format!("系統層級（WinHTTP）代理指向 {from}，但沒有程式在監聽，遊戲等讀取它的程式無法連線。已改回直連。"),
            ),
            Language::Simplified => (
                "网络设置已恢复",
                format!("系统级（WinHTTP）代理指向 {from}，但没有程序在监听，游戏等读取它的程序无法联网。已改回直连。"),
            ),
        };
        Notice::new(NoticeKind::Connection, title, &body)
    }

    /// The notice when the saved settings could not be read at start-up and were set aside, so that the window
    /// starts with the defaults. Shown whatever the switches.
    pub fn desktop_state_set_aside(&self) -> Notice {
        let (title, body) = match self.language() {
            Language::English => (
                "Settings reset",
                "The saved settings could not be read, so AnixOps Net started with the defaults. The unreadable file was kept in its data folder.",
            ),
            Language::Traditional => (
                "設定已重設",
                "無法讀取已儲存的設定，AnixOps Net 已以預設設定啟動。無法讀取的檔案已保留在資料資料夾中。",
            ),
            Language::Simplified => (
                "设置已重置",
                "无法读取已保存的设置，AnixOps Net 已以默认设置启动。无法读取的文件已保留在数据文件夹中。",
            ),
        };
        Notice::new(NoticeKind::Connection, title, body)
    }

    /// The notice when updating subscription `name` failed with `error`. Links in the error keep only their scheme
    /// and host: a subscription's address carries its token, and a notification shows on the lock screen.
    pub fn subscription_failed(&self, name: &str, error: &str) -> Option<Notice> {
        if !self.subscriptions {
            return None;
        }
        let title = match self.language() {
            Language::English => format!("Updating {name} failed"),
            Language::Traditional => format!("「{name}」更新失敗"),
            Language::Simplified => format!("“{name}”更新失败"),
        };
        Some(Notice {
            kind: NoticeKind::Subscription,
            title,
            body: app_log::redact(error).chars().take(200).collect(),
            open_url: None,
        })
    }

    /// What scripts posted, from the engine's answer to `{"cmd":"script_notifications"}`; none while script
    /// notifications are off (the answer is still read, so the engine's queue does not fill).
    pub fn script_notices(&self, answer: &Value) -> Vec<Notice> {
        if !self.scripts {
            return Vec::new();
        }
        answer
            .get("notifications")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .take(SCRIPT_NOTICES_PER_READ)
            .filter_map(|item| {
                let text = |key: &str| {
                    item.get(key)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim()
                        .to_string()
                };
                let (title, subtitle, content) = (text("title"), text("subtitle"), text("content"));
                if title.is_empty() && subtitle.is_empty() && content.is_empty() {
                    return None;
                }
                let body = [subtitle, content]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                let open_url = Some(text("open_url")).filter(|url| {
                    let lower = url.to_ascii_lowercase();
                    lower.starts_with("https://") || lower.starts_with("http://")
                });
                Some(Notice {
                    kind: NoticeKind::Script,
                    title: if title.is_empty() {
                        "AnixOps Net".to_string()
                    } else {
                        title
                    },
                    body,
                    open_url,
                })
            })
            .collect()
    }

    fn language(&self) -> Language {
        match self.language.as_str() {
            "en" => Language::English,
            "zh-Hant" => Language::Traditional,
            _ => Language::Simplified,
        }
    }
}

enum Language {
    Simplified,
    Traditional,
    English,
}

/// What a notification is about. A platform may let a newer notice of the connection or subscription kind
/// replace the older one, as iOS does, while script notices stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    /// An unexpected disconnect, or the Wi-Fi rules failing to connect.
    Connection,
    /// A failed subscription update.
    Subscription,
    /// What a plugin script posted.
    Script,
}

impl NoticeKind {
    /// The name the platforms read (`connection`, `subscription`, `script`).
    pub fn id(self) -> &'static str {
        match self {
            Self::Connection => "connection",
            Self::Subscription => "subscription",
            Self::Script => "script",
        }
    }
}

/// One system notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub kind: NoticeKind,
    pub title: String,
    pub body: String,
    /// An http(s) link a script attached; opened when the notification is clicked where the platform allows.
    pub open_url: Option<String>,
}

impl Notice {
    fn new(kind: NoticeKind, title: &str, body: &str) -> Self {
        Self {
            kind,
            title: title.to_string(),
            body: body.to_string(),
            open_url: None,
        }
    }
}

/// Tells an unexpected stop from a disconnect: the engine counts as expected to run from a successful connect
/// until the user disconnects, and a stop in between is reported once.
#[derive(Debug, Default)]
pub struct DisconnectWatch {
    expected: bool,
}

impl DisconnectWatch {
    pub fn connected(&mut self) {
        self.expected = true;
    }

    pub fn disconnected(&mut self) {
        self.expected = false;
    }

    /// `true` once when the engine is found stopped while it was expected to run.
    pub fn stopped_unexpectedly(&mut self, running: bool) -> bool {
        let stopped = self.expected && !running;
        if stopped {
            self.expected = false;
        }
        stopped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn settings_default_on_and_round_trip() {
        let path = std::env::temp_dir()
            .join(format!("app-notifications-{}", std::process::id()))
            .join("settings.json");
        assert_eq!(Settings::load(&path), Settings::default());
        let settings = Settings {
            scripts: false,
            language: "en".to_string(),
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        let partial: Settings = serde_json::from_str(r#"{"connection":false}"#).unwrap();
        assert!(partial.scripts && !partial.connection && partial.subscriptions);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn texts_follow_the_switches_and_language() {
        let mut settings = Settings::default();
        assert_eq!(settings.disconnected(false).unwrap().title, "连接已断开");
        settings.language = "en".to_string();
        assert_eq!(
            settings
                .subscription_failed("HK", "timed out")
                .unwrap()
                .title,
            "Updating HK failed"
        );
        settings.language = "zh-Hant".to_string();
        assert!(settings
            .disconnected(true)
            .unwrap()
            .body
            .contains("正在重新連線"));
        assert_eq!(
            settings.disconnected(false).unwrap().kind,
            NoticeKind::Connection
        );
        let failed = settings.on_demand_failed("timed out").unwrap();
        assert_eq!(failed.title, "Wi-Fi 規則未能連線");
        assert!(failed.body.ends_with("(timed out)"));
        assert_eq!(failed.kind, NoticeKind::Connection);
        let stopped = settings.on_demand_stopped("timed out", 5).unwrap();
        assert_eq!(stopped.title, "已停止自動重新連線");
        assert!(stopped.body.starts_with("連續 5 次沒有連上"));
        assert!(stopped.body.ends_with("(timed out)"));
        assert_eq!(stopped.kind, NoticeKind::Connection);
        assert_eq!(
            settings.subscription_failed("HK", "x").unwrap().kind,
            NoticeKind::Subscription
        );
        settings.connection = false;
        settings.subscriptions = false;
        assert!(settings.disconnected(false).is_none());
        assert!(settings.on_demand_failed("x").is_none());
        assert!(settings.on_demand_stopped("x", 5).is_none());
        assert!(settings.subscription_failed("HK", "x").is_none());
    }

    #[test]
    fn a_failed_subscription_notice_never_shows_the_subscription_token() {
        let settings = Settings::default();
        let notice = settings
            .subscription_failed(
                "HK",
                "error sending request for url (https://sub.example.com/link/SECRET?token=SECRET2)",
            )
            .unwrap();
        assert!(!notice.body.contains("SECRET"));
        assert!(notice.body.contains("https://sub.example.com/…"));
    }

    #[test]
    fn recovery_notices_follow_the_language_whatever_the_switches() {
        let mut settings = Settings {
            scripts: false,
            connection: false,
            subscriptions: false,
            language: String::new(),
        };
        assert_eq!(
            settings.proxy_restored_after_unclean_exit().title,
            "网络设置已恢复"
        );
        assert_eq!(settings.desktop_state_set_aside().title, "设置已重置");
        settings.language = "zh-Hant".to_string();
        assert_eq!(
            settings.proxy_restored_after_unclean_exit().title,
            "網路設定已還原"
        );
        assert_eq!(settings.desktop_state_set_aside().title, "設定已重設");
        settings.language = "en".to_string();
        let notice = settings.proxy_restored_after_unclean_exit();
        assert_eq!(notice.title, "Network settings restored");
        assert!(notice.open_url.is_none());
        assert_eq!(settings.desktop_state_set_aside().title, "Settings reset");
    }

    #[test]
    fn the_winhttp_notices_name_the_address_in_every_language_whatever_the_switches() {
        let mut settings = Settings {
            scripts: false,
            connection: false,
            subscriptions: false,
            language: String::new(),
        };
        for (language, title) in [
            ("", "网络设置已恢复"),
            ("zh-Hant", "網路設定已還原"),
            ("en", "Network settings restored"),
        ] {
            settings.language = language.to_string();
            for notice in [
                settings.winhttp_restored("127.0.0.1:7890"),
                settings.winhttp_reset("127.0.0.1:7890"),
            ] {
                assert_eq!(notice.title, title);
                assert!(notice.body.contains("127.0.0.1:7890"));
                assert!(notice.body.contains("WinHTTP"));
                assert_eq!(notice.kind, NoticeKind::Connection);
            }
        }
    }

    #[test]
    fn reads_script_notifications() {
        let answer = json!({"notifications": [
            {"title": "签到", "subtitle": "成功", "content": "+1", "open_url": "https://a.example"},
            {"title": "", "subtitle": "", "content": ""},
            {"title": "", "subtitle": "", "content": "only body", "open_url": "javascript:alert(1)"}
        ]});
        let mut settings = Settings::default();
        let notices = settings.script_notices(&answer);
        assert_eq!(notices.len(), 2);
        assert_eq!(notices[0].body, "成功\n+1");
        assert_eq!(notices[0].open_url.as_deref(), Some("https://a.example"));
        assert_eq!(notices[0].kind, NoticeKind::Script);
        assert_eq!(notices[0].kind.id(), "script");
        assert_eq!(notices[1].title, "AnixOps Net");
        assert_eq!(notices[1].open_url, None);
        settings.scripts = false;
        assert!(settings.script_notices(&answer).is_empty());
    }

    #[test]
    fn reports_an_unexpected_stop_once() {
        let mut watch = DisconnectWatch::default();
        assert!(!watch.stopped_unexpectedly(false));
        watch.connected();
        assert!(!watch.stopped_unexpectedly(true));
        assert!(watch.stopped_unexpectedly(false));
        assert!(!watch.stopped_unexpectedly(false));
        watch.connected();
        watch.disconnected();
        assert!(!watch.stopped_unexpectedly(false));
    }
}
