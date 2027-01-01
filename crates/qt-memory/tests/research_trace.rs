//! Replay a public TOML research session from sdk/check-dream-research.py.
//! The normal suite never makes a public request.
use qt_memory::dreaming::child::{ChildEvent, ChildOutcome, parse_json_mode_output};
use qt_memory::research::validate_research_output;

#[test]
#[ignore = "requires QT_RESEARCH_TRACE from the opt-in Wikipedia check"]
fn discovered_and_opened_public_evidence_reaches_the_parent() {
    let path = std::env::var_os("QT_RESEARCH_TRACE").expect("set QT_RESEARCH_TRACE");
    let stdout = std::fs::read_to_string(path).unwrap();
    let trace = parse_json_mode_output(&stdout);
    assert!(trace.diagnostics.is_empty());
    let mut outcome = ChildOutcome::completed(trace.final_output);
    outcome.events = trace.events;
    let accepted = validate_research_output(&outcome).unwrap();
    assert_eq!(accepted.source_urls, ["https://en.wikipedia.org/wiki/TOML"]);
    let document = &accepted.documents[0];
    assert_eq!(document["url"], accepted.source_urls[0]);
    let text = document["content"].as_str().unwrap().to_lowercase();
    assert!(text.contains("toml") && text.contains("configuration"));

    // A matching final URL alone cannot substitute for discovery or opening.
    for name in ["web_search", "web_fetch"] {
        let mut incomplete = outcome.clone();
        incomplete.events.retain(
            |event| !matches!(event, ChildEvent::ToolEnd { tool_name, .. } if tool_name == name),
        );
        assert!(validate_research_output(&incomplete).is_err());
    }
}
