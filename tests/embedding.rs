mod common;

use std::fs::{self, File};

use rust_csv_task::{
    CsvAccountsWriter, GenericCsvStreamReader, MemoryStore, PaymentProcessingPipeline,
    PaymentsEngine,
};
use tempfile::NamedTempFile;

use common::parse_accounts_csv;

#[test]
fn library_runs_the_pipeline_from_memory_to_a_file() -> anyhow::Result<()> {
    let input = "type,client,tx,amount\n\
                 deposit,1,1,10\n\
                 deposit,2,2,4\n\
                 dispute,1,1,\n\
                 withdrawal,2,3,1.5\n"
        .as_bytes();

    let output_file = NamedTempFile::new()?;
    let path = output_file.path();

    let reader = GenericCsvStreamReader::new(input);
    let writer = CsvAccountsWriter::new(File::create(path)?);
    let engine = PaymentsEngine::new(MemoryStore::default());
    PaymentProcessingPipeline::new(reader, writer, engine).run()?;

    let expected_accounts = parse_accounts_csv(
        "client,available,held,total,locked\n\
         1,0,10,10,false\n\
         2,2.5,0,2.5,false\n",
    );

    assert_eq!(
        parse_accounts_csv(&fs::read_to_string(path)?),
        expected_accounts
    );
    Ok(())
}
