use watcher_v2::Backend;

#[test]
fn unset_or_empty_env_defaults_to_bridge_without_warning() {
    let (backend, warning) = Backend::parse_flag(None);
    assert_eq!(backend, Backend::OsascriptBridge);
    assert!(warning.is_none(), "unexpected warning for unset env: {warning:?}");

    let (backend, warning) = Backend::parse_flag(Some(""));
    assert_eq!(backend, Backend::OsascriptBridge);
    assert!(warning.is_none(), "unexpected warning for empty env: {warning:?}");

    let (backend, warning) = Backend::parse_flag(Some("   "));
    assert_eq!(backend, Backend::OsascriptBridge);
    assert!(warning.is_none(), "unexpected warning for whitespace env: {warning:?}");
}

#[test]
fn valid_values_select_expected_backends() {
    assert_eq!(Backend::parse_flag(Some("observer")), (Backend::AxObserver, None));
    assert_eq!(Backend::parse_flag(Some("bridge")), (Backend::OsascriptBridge, None));
    assert_eq!(Backend::parse_flag(Some("poll")), (Backend::SafetyPoll, None));
}

#[test]
fn parsing_is_case_insensitive_and_trims_whitespace() {
    assert_eq!(Backend::parse_flag(Some("  OBSERVER\n")), (Backend::AxObserver, None));
    assert_eq!(Backend::parse_flag(Some("Bridge")), (Backend::OsascriptBridge, None));
    assert_eq!(Backend::parse_flag(Some("\tPoLl ")), (Backend::SafetyPoll, None));
}

#[test]
fn invalid_value_falls_back_to_bridge_with_warning() {
    let (backend, warning) = Backend::parse_flag(Some("ax"));
    assert_eq!(backend, Backend::OsascriptBridge);
    let msg = warning.expect("invalid backend must produce a warning line");
    assert!(msg.contains("QUILL_WATCHER_BACKEND"), "warning should name env var: {msg}");
    assert!(msg.contains("ax"), "warning should echo invalid value: {msg}");
    assert!(msg.contains("bridge"), "warning should mention fallback: {msg}");
}

#[test]
fn backend_flag_str_roundtrips_through_parse_flag() {
    for backend in [
        Backend::AxObserver,
        Backend::OsascriptBridge,
        Backend::SafetyPoll,
    ] {
        let flag = backend.as_flag_str();
        assert_eq!(Backend::parse_flag(Some(flag)), (backend, None));
    }
}

#[test]
fn backend_serde_names_remain_snake_case() {
    assert_eq!(
        serde_json::to_string(&Backend::AxObserver).unwrap(),
        r#""ax_observer""#
    );
    assert_eq!(
        serde_json::to_string(&Backend::OsascriptBridge).unwrap(),
        r#""osascript_bridge""#
    );
    assert_eq!(
        serde_json::to_string(&Backend::SafetyPoll).unwrap(),
        r#""safety_poll""#
    );
}
