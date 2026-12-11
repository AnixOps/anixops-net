//! 组网编辑命令与原生表单之间的转换。
use super::*;
use crate::mesh_own::{read_peer, NetworkForm, Request};

impl Forms {
    pub fn can_edit(&self) -> bool {
        !self.network_id.is_empty() && self.raw["network"]["canEdit"] == true
    }

    pub fn edit_form_request(&self) -> Option<Request> {
        self.can_edit().then(|| Request {
            command: "mesh_network_form",
            args: json!({"network": self.network_id}),
            changes: false,
        })
    }
}

impl NetworkForm {
    /// 只读取允许预填的字段。服务未给出端口字符串时隐藏该栏。
    pub fn prefill(answer: &Value, target: &str) -> Option<(Self, bool)> {
        if answer["name"].as_str()? != target {
            return None;
        }
        let listen = answer["listen"].as_str();
        let form = Self {
            name: target.to_owned(),
            secret: String::new(),
            peers: answer["peers"].as_str()?.to_owned(),
            address: answer["address"].as_str()?.to_owned(),
            standard: Some(answer["standard"].as_bool()?),
            listen: listen.unwrap_or_default().to_owned(),
        };
        Some((form, listen.is_some()))
    }

    /// 按保存时的含义比较。端口留空保留原值，其他无效输入仍需在关闭时提醒。
    pub fn edit_changed(&self, initial: &Self) -> bool {
        self.secret != initial.secret
            || self.standard != initial.standard
            || self.address.trim() != initial.address.trim()
            || (!self.listen.trim().is_empty()
                && (self.listen_port().is_none() || self.listen_port() != initial.listen_port()))
            || !self
                .peer_lines()
                .into_iter()
                .map(read_peer)
                .eq(initial.peer_lines().into_iter().map(read_peer))
    }

    pub fn edit_request(&self, forms: &Forms) -> Result<Request, &'static str> {
        if self.name != forms.network_id || !forms.can_edit() {
            return Err("not_allowed");
        }
        if self.problem_for(true).is_some() {
            return Err("invalid_argument");
        }
        let mut args = json!({
            "network": self.name, "secret": self.secret, "peers": self.peers,
            "address": self.address, "standard": self.standard,
        });
        if !self.listen.trim().is_empty() {
            args["listen"] = json!(self.listen);
        }
        Ok(Request {
            command: "edit_mesh_network",
            args,
            changes: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_own::{Change, FormProblem};

    fn editable() -> Forms {
        let status = Status::read(&demo::status(Language::English, Some("edit")));
        Forms::new(&status, None, None).unwrap()
    }

    #[test]
    fn scoped_ipv6_peers_round_trip_with_numeric_scopes_only() {
        let mut answer = demo::answer("mesh_network_form");
        answer["peers"] = json!("udp://[2001:db8::1%0007]:443");
        let (form, _) = NetworkForm::prefill(&answer, "office").unwrap();
        assert_eq!(
            form.edit_request(&editable()).unwrap().args["peers"],
            answer["peers"]
        );
        assert_eq!(read_peer(&form.peers).unwrap().server, "2001:db8::1%0007");
        for scope in ["", "+1", "eth0", "4294967296", "3%4"] {
            assert!(read_peer(&format!("[2001:db8::1%{scope}]")).is_none());
        }
    }

    #[test]
    fn clearing_a_saved_port_is_not_an_edit() {
        let (initial, _) =
            NetworkForm::prefill(&demo::answer("mesh_network_form"), "office").unwrap();
        let mut form = initial.clone();
        for port in ["", "  ", " 011010 "] {
            form.listen = port.into();
            assert!(!form.edit_changed(&initial));
        }
        form.listen = "11011".into();
        assert!(form.edit_changed(&initial));
        form.listen.clear();
        form.address = "192.0.2.6/24".into();
        assert!(form.edit_changed(&initial));
        let request = form.edit_request(&editable()).unwrap();
        assert!(request.args.get("listen").is_none());
    }

    #[test]
    fn edit_reuses_add_validation_but_keeps_the_secret() {
        let forms = editable();
        let read = forms.edit_form_request().unwrap();
        assert!(!read.changes);
        assert_eq!(read.command, "mesh_network_form");
        assert_eq!(read.args, json!({"network": "office"}));
        let answer = demo::answer(read.command);
        let (mut form, visible) = NetworkForm::prefill(&answer, &forms.network_id).unwrap();
        assert!(visible);
        assert_eq!(form.listen, "11010");
        assert_eq!(form.problem(), Some(FormProblem::Secret));
        assert!(form.config().is_none());
        form.listen = "65536".into();
        assert_eq!(form.problem_for(true), Some(FormProblem::Port));
        assert!(form.edit_request(&forms).is_err());
        form.listen = "11011".into();
        let save = Change::Edit(form).request(&forms).unwrap();
        assert!(save.changes);
        assert_eq!(save.command, "edit_mesh_network");
        assert_eq!(
            save.args,
            json!({
                "network": "office", "peers": "udp://192.0.2.10:11010", "secret": "",
                "address": "192.0.2.5/24", "listen": "11011", "standard": false,
            })
        );
    }

    #[test]
    fn unencrypted_network_explains_why_edit_is_missing() {
        let answers = Answers {
            status: Status::read(&json!({"network": {
                "id": "office", "security": "none", "canEdit": false,
                "editRefusal": "edit_unencrypted"
            }})),
            entry: Entry::read(&json!({})),
            members: Members::read(&json!({})),
            notices: Vec::new(),
            region: None,
            subnets: None,
            paths: None,
            failed: Failed::default(),
        };
        let language = Language::English;
        let page = shown(
            language,
            Link::Connected,
            false,
            Some(&answers),
            false,
            &Query::default(),
            None,
        );
        assert!(!page.forms.unwrap().can_edit());
        let reason = Words(language).get("mesh.failure.edit_unencrypted");
        assert!(page.notices.iter().any(|notice| notice.text == reason));
    }

    #[test]
    fn edits_require_the_same_editable_network_and_an_explicit_mode() {
        let mut forms = editable();
        let mut answer = demo::answer("mesh_network_form");
        answer.as_object_mut().unwrap().remove("listen");
        let (legacy, visible) = NetworkForm::prefill(&answer, "office").unwrap();
        assert!(!visible);
        let request = legacy.edit_request(&forms).unwrap();
        assert!(request.args.get("listen").is_none());
        answer["listen"] = Value::Null;
        let (form, visible) = NetworkForm::prefill(&answer, "office").unwrap();
        assert!(!visible);
        assert!(form
            .edit_request(&forms)
            .unwrap()
            .args
            .get("listen")
            .is_none());
        assert!(NetworkForm::prefill(&answer, "other").is_none());
        answer["standard"] = Value::Null;
        assert!(NetworkForm::prefill(&answer, "office").is_none());
        forms.network_id = "other".into();
        assert!(form.edit_request(&forms).is_err());
        forms.network_id = "office".into();
        for flag in [Value::Null, json!(false)] {
            forms.raw["network"]["canEdit"] = flag;
            assert!(forms.edit_form_request().is_none());
            assert!(form.edit_request(&forms).is_err());
        }
    }
}
