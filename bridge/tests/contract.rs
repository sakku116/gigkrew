use gigkrew_bridge::protocol::{RigCommand, ServerEvent, Wire};
use serde_json::Value;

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
