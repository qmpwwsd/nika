use super::*;

#[test]
fn pos_hex16_ids() {
    for t in ["0000000000000000", "0123456789abcdef"] {
        assert!(RunId::parse(t).is_ok());
        assert!(Sig::parse(t).is_ok());
    }
}

#[test]
fn neg_hex16_ids() {
    for t in [
        "",
        "0123456789ABCDEF",
        "0123456789abcde",
        "0123456789abcdef0",
        "0123456789abcdeg",
    ] {
        assert!(RunId::parse(t).is_err());
        assert!(Sig::parse(t).is_err());
    }
}

#[test]
fn pos_run_id_from_bytes() {
    let bytes = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
    assert_eq!(RunId::from_bytes(bytes).as_str(), "0123456789abcdef");
}

#[test]
fn pos_names() {
    assert!(PluginName::parse("demo-plugin@market_1").is_ok());
    assert!(CommandName::parse("ns:cmd.v2").is_ok());
    assert!(SkillName::parse("A1._-").is_ok());
    assert!(TemplateName::parse("my_rules-2.md").is_ok());
    assert!(RcPrefix::parse("demo").is_ok());
    assert!(RcName::parse(&"a".repeat(64)).is_ok());
    assert!(KindName::parse("data-analyst").is_ok());
    assert!(SubagentId::parse(&"a".repeat(64)).is_ok());
    assert!(ToolUseId::parse(&"_".repeat(128)).is_ok());
}

#[test]
fn neg_names() {
    for t in ["", "a@", "@b", "a@b@c", "a b@c"] {
        assert!(PluginName::parse(t).is_err(), "{t}");
    }
    for t in ["", ":x", "-x", "a b"] {
        assert!(CommandName::parse(t).is_err(), "{t}");
    }
    for t in ["a:b", "_x", ".x"] {
        assert!(SkillName::parse(t).is_err(), "{t}");
    }
    for t in ["x.txt", ".md", "a b.md", &format!("{}.md", "a".repeat(65))] {
        assert!(TemplateName::parse(t).is_err(), "{t}");
    }
    for t in ["-a", "A", &"a".repeat(21)] {
        assert!(RcPrefix::parse(t).is_err(), "{t}");
    }
    assert!(SubagentId::parse(&"a".repeat(65)).is_err());
    assert!(ToolUseId::parse(&"a".repeat(129)).is_err());
    for t in ["-x", "Coder", &"a".repeat(41)] {
        assert!(KindName::parse(t).is_err(), "{t}");
    }
}

#[test]
fn pos_image_ref_parts() {
    assert_eq!(ImageRef::parse("12:3.4").unwrap().parts(), (12, 3, Some(4)));
    assert_eq!(ImageRef::parse("0:0").unwrap().parts(), (0, 0, None));
    let widest = ImageRef::parse("999999999999999:99999.999").unwrap();
    assert_eq!(widest.parts(), (999_999_999_999_999, 99_999, Some(999)));
}

#[test]
fn neg_image_ref() {
    for t in [
        "",
        "1",
        "1:",
        ":1",
        "1:2.",
        "1:2.1234",
        "1234567890123456:1",
        "1:123456",
        "a:1",
    ] {
        assert!(ImageRef::parse(t).is_err(), "{t}");
    }
}

#[test]
fn pos_names_are_plain_strings_with_display() {
    let name = SkillName::parse("demo").unwrap();
    assert_eq!(name.to_string(), "demo");
    assert_eq!(serde_json::to_string(&name).unwrap(), r#""demo""#);
    assert_eq!(
        serde_json::from_str::<SkillName>(r#""demo""#).unwrap(),
        name
    );
}

#[test]
fn neg_names_refuse_to_deserialize_when_invalid() {
    assert!(serde_json::from_str::<SkillName>(r#""a:b""#).is_err());
    assert!(serde_json::from_str::<ImageRef>(r#""1""#).is_err());
}
