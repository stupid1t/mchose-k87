use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use serde_json::Value;

fn run(args: &[&str]) -> std::process::Output {
    cargo_bin_cmd!("mchose-k87").args(args).output().unwrap()
}

fn json_stdout(output: &std::process::Output) -> Value {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("stdout must be valid JSON")
}

#[test]
fn help_leads_with_examples_and_documents_exit_codes() {
    cargo_bin_cmd!("mchose-k87")
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("EXAMPLES"))
        .stdout(predicate::str::contains("EXIT CODES"))
        .stdout(predicate::str::contains("mchose-k87 light set"))
        .stderr(predicate::str::is_empty());
}

#[test]
fn no_arguments_prints_overview_instead_of_hanging() {
    cargo_bin_cmd!("mchose-k87")
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage: mchose-k87"))
        .stdout(predicate::str::contains("doctor"))
        .stderr(predicate::str::is_empty());
}

#[test]
fn unknown_command_is_usage_error_with_empty_stdout() {
    cargo_bin_cmd!("mchose-k87")
        .arg("deplooy")
        .assert()
        .code(2)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("error:"));
}

#[test]
fn json_parse_errors_use_structured_error_envelope_on_stderr() {
    let output = run(&["--json", "light", "status", "--zone", "nope"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let error: Value = serde_json::from_slice(&output.stderr).expect("JSON error envelope");
    assert_eq!(error["status"], "error");
    assert_eq!(error["error"]["code"], "USAGE_ERROR");
    assert_eq!(error["error"]["transient"], false);
    assert!(error["error"]["fix"].as_str().unwrap().contains("--help"));
}

#[test]
fn effects_json_uses_stable_success_envelope() {
    let output = run(&["effects", "--zone", "indicator", "--json"]);
    let value = json_stdout(&output);
    assert_eq!(value["status"], "ok");
    assert_eq!(value["data"]["zone"], "indicator");
    assert_eq!(value["data"]["zone_label"], "指示灯");
    assert_eq!(value["data"]["effects"].as_array().unwrap().len(), 4);
    assert_eq!(value["warnings"], serde_json::json!([]));
    assert_eq!(value["metadata"]["schema_version"], "1.0");
    assert!(value["metadata"]["duration_ms"].is_u64());
    assert!(!value["data"]["next_steps"].as_array().unwrap().is_empty());
    assert!(output.stderr.is_empty());
}

#[test]
fn fields_filters_json_but_rejects_unknown_or_non_json_use() {
    let output = run(&[
        "--json",
        "effects",
        "--zone",
        "ambient",
        "--fields",
        "zone,effects",
    ]);
    let value = json_stdout(&output);
    let object = value["data"].as_object().unwrap();
    assert_eq!(object.len(), 2);
    assert!(object.contains_key("zone"));
    assert!(object.contains_key("effects"));

    let unknown = run(&[
        "--json",
        "effects",
        "--zone",
        "ambient",
        "--fields",
        "zone,missing",
    ]);
    assert_eq!(unknown.status.code(), Some(2));
    let error: Value = serde_json::from_slice(&unknown.stderr).unwrap();
    assert_eq!(error["error"]["code"], "INPUT_INVALID");

    let human = run(&["effects", "--zone", "ambient", "--fields", "zone"]);
    assert_eq!(human.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&human.stderr).contains("--fields requires --json"));
}

#[test]
fn quiet_output_is_composable_and_contains_no_ansi() {
    let output = run(&["effects", "--zone", "indicator", "--quiet"]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "flow\nrainbow\nsolid\nbreathing\n"
    );
}

#[test]
fn piped_human_output_has_no_ansi_sequences() {
    let output = run(&["effects", "--zone", "indicator"]);
    assert!(output.status.success());
    assert!(!output.stdout.contains(&0x1b));
    assert!(String::from_utf8(output.stdout).unwrap().contains("常亮"));
}

#[test]
fn help_json_exposes_discovery_contract() {
    let value = json_stdout(&run(&["--help-json"]));
    assert_eq!(value["status"], "ok");
    assert_eq!(value["data"]["name"], "mchose-k87");
    assert!(value["data"]["commands"]["doctor"].is_object());
    assert!(value["data"]["commands"]["device status"].is_object());
    assert!(value["data"]["commands"]["settings set"].is_object());
    assert!(value["data"]["commands"]["light set"].is_object());
    assert_eq!(value["data"]["exit_codes"]["75"], "temporary timeout");
}

#[test]
fn doctor_json_reports_offline_auth_and_checks_without_crashing() {
    let value = json_stdout(&run(&["--json", "doctor"]));
    assert_eq!(value["status"], "ok");
    assert_eq!(value["data"]["auth_required"], false);
    assert!(value["data"]["healthy"].is_boolean());
    assert!(value["data"]["checks"].as_array().unwrap().len() >= 4);
}

#[test]
fn completions_are_available_as_raw_script_or_json() {
    let raw = run(&["completions", "powershell"]);
    assert!(raw.status.success());
    let text = String::from_utf8(raw.stdout).unwrap();
    assert!(text.contains("Register-ArgumentCompleter") || text.contains("mchose-k87"));

    let value = json_stdout(&run(&["--json", "completions", "powershell"]));
    assert_eq!(value["data"]["shell"], "powershell");
    assert!(
        value["data"]["script"]
            .as_str()
            .unwrap()
            .contains("mchose-k87")
    );
}

#[test]
fn version_is_machine_friendly() {
    cargo_bin_cmd!("mchose-k87")
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::starts_with("mchose-k87 0.2.0"));
}

#[test]
fn settings_validation_rejects_unsupported_values_before_touching_hardware() {
    for args in [
        ["settings", "set", "--report-rate", "3000", "--json"],
        ["settings", "set", "--sleep-minutes", "75", "--json"],
    ] {
        let output = run(&args);
        assert_eq!(output.status.code(), Some(2));
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["status"], "error");
        assert_eq!(error["error"]["code"], "USAGE_ERROR");
    }
}
