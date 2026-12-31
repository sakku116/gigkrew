use gigkrew_bridge::protocol::{RigCommand, ServerEvent, Wire};
use serde_json::{Value, json};

#[test]
fn v1_rejects_unknown_modifiers_and_incomplete_assign_feedback() {
    let command = json!({
        "v": "v1", "type": "modified", "modifier": "invalid",
        "action": { "type": "vpot_press", "strip": 0 }
    });
    assert!(serde_json::from_value::<Wire<RigCommand>>(command).is_err());
    let fixtures: Value =
        serde_json::from_str(include_str!("../../contracts/v1-fixtures.json")).unwrap();
    let mut event = fixtures["events"][0].clone();
    event["snapshot"]["assign_mode"]
        .as_object_mut()
        .unwrap()
        .remove("send");
    assert!(serde_json::from_value::<Wire<ServerEvent>>(event).is_err());
}

#[test]
fn v1_fixtures_round_trip() {
    let fixtures: Value =
        serde_json::from_str(include_str!("../../contracts/v1-fixtures.json")).unwrap();
    for fixture in fixtures["commands"].as_array().unwrap() {
        let command: Wire<RigCommand> = serde_json::from_value(fixture.clone()).unwrap();
        assert_eq!(serde_json::to_value(command).unwrap(), *fixture);
    }
    for fixture in fixtures["events"].as_array().unwrap() {
        let event: Wire<ServerEvent> = serde_json::from_value(fixture.clone()).unwrap();
        assert_eq!(serde_json::to_value(event).unwrap(), *fixture);
    }
}
