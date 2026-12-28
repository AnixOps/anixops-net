//! The answers the iPhone app builds in Swift (`apps/ios/Sources/NetworkCorePhoneLink`) are these types: the same
//! file is read by `PhoneLinkTypesTests`, and here it must survive being read and written again unchanged.

use client_mcp::{LogLine, NodeGroup, Status};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

fn round_trip<T: DeserializeOwned + Serialize>(value: &Value) {
    let read: T = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(read).unwrap(), *value);
}

#[test]
fn the_phones_answers_are_the_backend_types() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/phone_answers.json")).unwrap();
    for status in fixture["status"].as_array().unwrap() {
        round_trip::<Status>(status);
    }
    round_trip::<Vec<NodeGroup>>(&fixture["nodes"]);
    round_trip::<Vec<LogLine>>(&fixture["logs"]);
}
