//! 组网编辑命令与原生表单之间的转换。
use client_view::mesh_form;

use super::*;
use crate::mesh_own::{NetworkForm, Request};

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
    pub fn prefill(answer: &Value, target: &str) -> Result<(Self, bool), &'static str> {
        if answer["name"].as_str() != Some(target) {
            return Err("invalid_argument");
        }
        if answer["fieldEdits"] != true {
            return Err("edit_requires_update");
        }
        let listen = answer["listen"].as_str();
        let form = Self {
            name: target.to_owned(),
            secret: String::new(),
            peers: answer["peers"]
                .as_str()
                .ok_or("invalid_argument")?
                .to_owned(),
            address: answer["address"]
                .as_str()
                .ok_or("invalid_argument")?
                .to_owned(),
            // A service that does not know the field has no range.
            range: answer["range"].as_str().unwrap_or_default().to_owned(),
            // The service says whether the kernel takes a blank address; a service that does not say takes none.
            auto_address: crate::mesh_own::auto_address_of(answer),
            // Only the add form has the switch; the network's settings change it later.
            dns: true,
            standard: Some(answer["standard"].as_bool().ok_or("invalid_argument")?),
            listen: listen.unwrap_or_default().to_owned(),
        };
        Ok((form, listen.is_some()))
    }

    pub(crate) fn review(&self, initial: Option<&Self>) -> Value {
        mesh_form::review(&json!({
            "current": self.review_fields(),
            "initial": initial.map(Self::review_fields),
            "secretEntered": !self.secret.is_empty(),
        }))
    }

    fn review_fields(&self) -> Value {
        json!({
            "peers": self.peers, "address": self.address, "range": self.range,
            "standard": self.standard, "listen": self.listen,
        })
    }

    pub fn edit_request(&self, forms: &Forms, initial: &Self) -> Result<Request, &'static str> {
        if self.name != forms.network_id {
            return Err("edit_switched");
        }
        if !forms.can_edit() {
            return Err("not_allowed");
        }
        let review = self.review(Some(initial));
        if self.problem_with_review(true, &review).is_some() {
            return Err("invalid_argument");
        }
        let mut args = json!({"network": self.name});
        for field in review["fields"].as_array().ok_or("invalid_argument")? {
            let key = field.as_str().ok_or("invalid_argument")?;
            args[key] = match key {
                "peers" => json!(self.peers),
                "address" => json!(self.address),
                "range" => json!(self.range),
                "standard" => json!(self.standard),
                "listen" => json!(review["listen"].as_str().ok_or("invalid_argument")?),
                "secret" => json!(self.secret),
                _ => return Err("invalid_argument"),
            };
        }
        // The address and the range are one plan: the service reads the one not sent from the saved file, which may
        // still hold the old range of an address that is fixed now.
        if args.get("address").is_some() || args.get("range").is_some() {
            args["address"] = json!(self.address);
            args["range"] = json!(self.range);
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
    use crate::mesh_own::{read_peer, Change, FormProblem};

    fn editable() -> Forms {
        let status = Status::read(&demo::status(Language::English, Some("edit")));
        Forms::new(&status, None, None).unwrap()
    }

    #[test]
    fn scoped_ipv6_peers_round_trip_with_numeric_scopes_only() {
        let mut answer = demo::answer("mesh_network_form");
        let (initial, _) = NetworkForm::prefill(&answer, "office").unwrap();
        answer["peers"] = json!("udp://[2001:db8::1%0007]:443");
        let (form, _) = NetworkForm::prefill(&answer, "office").unwrap();
        assert_eq!(
            form.edit_request(&editable(), &initial).unwrap().args["peers"],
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
        for port in ["", "  ", "11010", " 011010 "] {
            form.listen = port.into();
            assert_eq!(form.review(Some(&initial))["changed"], false);
        }
        form.listen = "11011".into();
        assert_eq!(form.review(Some(&initial))["changed"], true);
        form.address = "192.0.2.6/24".into();
        for port in ["", "11010", " 011010 "] {
            form.listen = port.into();
            assert_eq!(form.review(Some(&initial))["changed"], true);
            let request = form.edit_request(&editable(), &initial).unwrap();
            assert_eq!(
                request.args,
                json!({"network":"office","address":"192.0.2.6/24","range":""})
            );
        }
    }

    #[test]
    fn the_range_is_prefilled_and_travels_with_the_address() {
        let mut answer = demo::answer("mesh_network_form");
        answer["address"] = json!("");
        answer["range"] = json!("10.9.0.0/24");
        answer["standard"] = json!(true);
        // The range belongs to a kernel that takes a blank address; the demo one does not yet.
        answer["autoAddress"] = json!(true);
        let (initial, _) = NetworkForm::prefill(&answer, "office").unwrap();
        assert_eq!(
            (initial.address.as_str(), initial.range.as_str()),
            ("", "10.9.0.0/24")
        );
        assert_eq!(initial.problem_for(true), None);
        let forms = editable();
        // Nothing changed, nothing to send.
        assert_eq!(initial.review(Some(&initial))["changed"], false);
        let mut form = initial.clone();
        form.range = " 10.10.0.0/24 ".into();
        assert_eq!(
            form.edit_request(&forms, &initial).unwrap().args,
            json!({"network": "office", "address": "", "range": " 10.10.0.0/24 "})
        );
        // A range that is not private is refused before anything is sent.
        form.range = "198.51.100.0/24".into();
        assert_eq!(form.problem_for(true), Some(FormProblem::Range));
        assert!(form.edit_request(&forms, &initial).is_err());
        // A fixed address cannot keep the range; clearing both sends the plan whole.
        form.address = "10.9.0.5/24".into();
        assert_eq!(form.problem_for(true), Some(FormProblem::RangeWithAddress));
        form.range.clear();
        assert_eq!(
            form.edit_request(&forms, &initial).unwrap().args,
            json!({"network": "office", "address": "10.9.0.5/24", "range": ""})
        );
        // Forward secrecy needs the fixed address.
        let mut secure = initial.clone();
        secure.standard = Some(false);
        assert_eq!(
            secure.problem_for(true),
            Some(FormProblem::AutoNeedsStandard)
        );
        // A service that does not know the field has no range.
        answer.as_object_mut().unwrap().remove("range");
        assert_eq!(NetworkForm::prefill(&answer, "office").unwrap().0.range, "");
    }

    #[test]
    fn editing_security_omits_equivalent_peers_and_address() {
        let (initial, _) =
            NetworkForm::prefill(&demo::answer("mesh_network_form"), "office").unwrap();
        let mut form = initial.clone();
        form.peers = " UDP://192.0.2.10 ".into();
        form.address.push(' ');
        form.standard = Some(true);
        let request = form.edit_request(&editable(), &initial).unwrap();
        assert_eq!(request.args, json!({"network":"office","standard":true}));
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
        let initial = form.clone();
        assert_eq!(form.problem(), Some(FormProblem::Secret));
        assert!(form.config().is_none());
        form.listen = "65536".into();
        assert_eq!(form.problem_for(true), Some(FormProblem::Port));
        assert!(form.edit_request(&forms, &initial).is_err());
        form.listen = "11011".into();
        let mut switched = editable();
        switched.network_id = "other".into();
        assert!(matches!(
            form.edit_request(&switched, &initial),
            Err("edit_switched")
        ));
        let save = Change::Edit {
            current: form,
            initial: Box::new(initial),
        }
        .request(&forms)
        .unwrap();
        assert!(save.changes);
        assert_eq!(save.command, "edit_mesh_network");
        assert_eq!(save.args, json!({"network": "office", "listen": "11011"}));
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
    fn only_explicit_field_edit_support_opens_the_editor() {
        let mut answer = demo::answer("mesh_network_form");
        assert!(NetworkForm::prefill(&answer, "office").is_ok());
        answer.as_object_mut().unwrap().remove("fieldEdits");
        let refused = |answer: &Value| {
            let code = NetworkForm::prefill(answer, "office").unwrap_err();
            assert_eq!(code, "edit_requires_update");
            let words = Words(Language::English);
            assert_eq!(
                failure(&words, Some(code)),
                words.get("mesh.failure.edit_requires_update")
            );
        };
        refused(&answer);
        for flag in [json!(false), Value::Null, json!("true"), json!(1)] {
            answer["fieldEdits"] = flag;
            refused(&answer);
        }
    }

    #[test]
    fn edits_require_the_same_editable_network_and_an_explicit_mode() {
        let mut forms = editable();
        let mut answer = demo::answer("mesh_network_form");
        answer.as_object_mut().unwrap().remove("listen");
        let (legacy, visible) = NetworkForm::prefill(&answer, "office").unwrap();
        assert!(!visible);
        let request = legacy.edit_request(&forms, &legacy).unwrap();
        assert!(request.args.get("listen").is_none());
        answer["listen"] = Value::Null;
        let (form, visible) = NetworkForm::prefill(&answer, "office").unwrap();
        assert!(!visible);
        assert!(form
            .edit_request(&forms, &form)
            .unwrap()
            .args
            .get("listen")
            .is_none());
        assert!(NetworkForm::prefill(&answer, "other").is_err());
        answer["standard"] = Value::Null;
        assert!(NetworkForm::prefill(&answer, "office").is_err());
        forms.network_id = "other".into();
        assert!(form.edit_request(&forms, &form).is_err());
        forms.network_id = "office".into();
        for flag in [Value::Null, json!(false)] {
            forms.raw["network"]["canEdit"] = flag;
            assert!(forms.edit_form_request().is_none());
            assert!(form.edit_request(&forms, &form).is_err());
        }
    }
}
