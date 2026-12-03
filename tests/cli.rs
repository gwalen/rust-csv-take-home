mod common;

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::cargo::cargo_bin_cmd;

use common::parse_accounts_csv;

fn create_data_path(file_name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(file_name)
}

#[test]
fn every_sample_file_gives_its_expected_accounts() {
    let mut checked_sample_count = 0;
    for dir_entry in fs::read_dir(create_data_path("")).unwrap() {
        let input_path = dir_entry.unwrap().path();
        let input_file_name = input_path.file_name().unwrap().to_string_lossy();
        if input_file_name.ends_with(".expected.csv") {
            continue;
        }
        let expected_csv = fs::read_to_string(input_path.with_extension("expected.csv")).unwrap();
        let expected_accounts = parse_accounts_csv(&expected_csv);
        let output = cargo_bin_cmd!().arg(&input_path).output().unwrap();

        assert!(output.status.success(), "{input_file_name} failed");
        let accounts = parse_accounts_csv(&String::from_utf8(output.stdout).unwrap());
        assert_eq!(accounts, expected_accounts, "{input_file_name}");
        checked_sample_count += 1;
    }
    assert!(checked_sample_count > 0, "no sample files found");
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
    cargo_bin_cmd!()
        .arg(create_data_path("missing.csv"))
        .assert()
        .failure();
}

#[test]
fn no_arguments_exit_with_an_error() {
    cargo_bin_cmd!().assert().failure();
}
