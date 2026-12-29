//! What `app.log` keeps about joining a mesh network: what the engine answered to a join, save or leave, and each
//! change of the state its status reports afterwards, with why the address is still being chosen. Codes only, no
//! addresses and no details.

use super::*;

impl Backend {
    /// Logs the answer to a `what` (`join` or `leave`) of `name`, and lets the next status be logged again.
    pub(super) fn log_mesh_answer(&self, what: &str, name: &str, answer: &Result<Value, String>) {
        let outcome = match answer {
            Ok(answer) if answer.get("ok") == Some(&Value::Bool(false)) => {
                format!("refused ({})", code(&answer["error"]["code"]))
            }
            Ok(_) => "accepted".to_string(),
            Err(error) => format!("failed: {}", app_log::redact(error)),
        };
        self.log(LogLevel::Info, &format!("mesh {what} {name}: {outcome}"));
        self.mesh_logged().clear();
    }

    /// Logs `status` when what [`summary`] says of it differs from the last one logged.
    pub(super) fn log_mesh_status(&self, status: &Value) {
        let Some(line) = summary(status) else {
            return;
        };
        let mut last = self.mesh_logged();
        if *last != line {
            self.log(LogLevel::Info, &line);
            *last = line;
        }
    }

    fn mesh_logged(&self) -> std::sync::MutexGuard<'_, String> {
        self.mesh_logged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// A code of the status, or `-`.
fn code(value: &Value) -> &str {
    value.as_str().unwrap_or("-")
}

/// One line about the network a status shows; `None` when it shows none.
fn summary(status: &Value) -> Option<String> {
    let network = &status["network"];
    let id = network["id"].as_str()?;
    let acquisition = &status["self"]["addressAcquisition"];
    Some(format!(
        "mesh status {id}: state={} failure={} address={} reason={}",
        code(&network["state"]),
        code(&network["failure"]["code"]),
        code(&acquisition["state"]),
        code(&acquisition["reason"]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_status_line_says_why_the_address_is_missing_and_no_address() {
        let status = json!({
            "network": {"id": "office", "state": "joining", "failure": null},
            "self": {"address": "10.144.1.7", "addressAcquisition": {"state": "acquiring", "reason": "initial_sync"}},
        });
        assert_eq!(
            summary(&status).as_deref(),
            Some(
                "mesh status office: state=joining failure=- address=acquiring reason=initial_sync"
            )
        );
        assert_eq!(summary(&json!({"network": null})), None);
    }
}
