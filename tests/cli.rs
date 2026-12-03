mod common;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;

use assert_cmd::cargo::cargo_bin_cmd;

use common::parse_accounts_csv;

fn create_data_path(file_name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(file_name)
}

#[test]
fn every_sample_file_gives_its_expected_accounts_in_both_modes() {
    let mut checked_sample_count = 0;
    for dir_entry in fs::read_dir(create_data_path("")).unwrap() {
        let input_path = dir_entry.unwrap().path();
        let input_file_name = input_path.file_name().unwrap().to_string_lossy();
        if input_file_name.ends_with(".expected.csv") {
            continue;
        }
        let expected_csv = fs::read_to_string(input_path.with_extension("expected.csv")).unwrap();
        let expected_accounts = parse_accounts_csv(&expected_csv);
        for mode in ["basic", "two-pass"] {
            let output = cargo_bin_cmd!()
                .arg(&input_path)
                .args(["--mode", mode])
                .output()
                .unwrap();

            assert!(
                output.status.success(),
                "{input_file_name} in {mode} mode failed"
            );
            let accounts = parse_accounts_csv(&String::from_utf8(output.stdout).unwrap());
            assert_eq!(
                accounts, expected_accounts,
                "{input_file_name} in {mode} mode"
            );
        }
        checked_sample_count += 1;
    }
    assert!(checked_sample_count > 0, "no sample files found");
}

#[test]
fn default_mode_runs_without_the_mode_flag() {
    let output = cargo_bin_cmd!()
        .arg(create_data_path("spec_example.csv"))
        .output()
        .unwrap();

    assert!(output.status.success());
    let expected_csv = fs::read_to_string(create_data_path("spec_example.expected.csv")).unwrap();
    let accounts = parse_accounts_csv(&String::from_utf8(output.stdout).unwrap());
    assert_eq!(accounts, parse_accounts_csv(&expected_csv));
}

#[test]
fn header_only_input_prints_only_the_header() {
    let output = cargo_bin_cmd!()
        .arg(create_data_path("header_only.csv"))
        .output()
        .unwrap();

    assert!(output.status.success());
    let expected_csv = fs::read_to_string(create_data_path("header_only.expected.csv")).unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected_csv);
}

#[test]
fn bad_rows_are_logged_to_stderr_and_stdout_holds_only_the_csv() {
    let output = cargo_bin_cmd!()
        .arg(create_data_path("bad_rows.csv"))
        .output()
        .unwrap();

    assert!(output.status.success());
    parse_accounts_csv(&String::from_utf8(output.stdout).unwrap());
    assert!(!output.stderr.is_empty());
    assert!(
        !output.stderr.contains(&0x1b),
        "stderr holds ANSI escape codes"
    );
}

#[test]
fn missing_file_exits_with_an_error() {
    for mode in ["basic", "two-pass"] {
        cargo_bin_cmd!()
            .arg(create_data_path("missing.csv"))
            .args(["--mode", mode])
            .assert()
            .failure();
    }
}

#[cfg(unix)]
#[test]
fn two_pass_mode_on_a_pipe_exits_with_an_error() {
    let spec_example_csv = fs::read(create_data_path("spec_example.csv")).unwrap();

    cargo_bin_cmd!()
        .args(["/dev/stdin", "--mode", "two-pass"])
        .write_stdin(spec_example_csv)
        .assert()
        .failure();
}

#[cfg(unix)]
#[test]
fn two_pass_mode_reads_stdin_redirected_from_a_file() {
    let spec_example_file = File::open(create_data_path("spec_example.csv")).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_rust-csv-task"))
        .args(["/dev/stdin", "--mode", "two-pass"])
        .stdin(spec_example_file)
        .output()
        .unwrap();

    assert!(output.status.success());
    let expected_csv = fs::read_to_string(create_data_path("spec_example.expected.csv")).unwrap();
    let accounts = parse_accounts_csv(&String::from_utf8(output.stdout).unwrap());
    assert_eq!(accounts, parse_accounts_csv(&expected_csv));
}

#[test]
fn wrong_arguments_exit_with_an_error() {
    cargo_bin_cmd!().assert().failure();
    cargo_bin_cmd!()
        .arg(create_data_path("spec_example.csv"))
        .args(["--mode", "fast"])
        .assert()
        .failure();
}
