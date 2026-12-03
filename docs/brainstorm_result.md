# Brainstorm result

Decisions from the design brainstorm for the toy payments engine
(task: `docs-prv/Rust_Coding_Challenge.md`, starting notes: `docs/initial_notes.md`).

Note: the two-pass mode and `--mode` flag were later moved to the
`basic-and-two-pass-optimization-modes` branch; this branch builds only the basic mode.

## 1. Input and streaming

- Read the CSV row by row with the `csv` crate (`Reader::deserialize`). The input file is
  never loaded whole into memory.
- Set the reader to `Trim::All`, so rows with spaces parse, and `flexible(true)`, so dispute,
  resolve and chargeback rows parse without an amount column.
- The engine does not know where transactions come from. Its only entry point is:

  ```rust
  pub fn process(&mut self, transaction: Transaction) -> Result<(), TxError>
  ```

## 2. Amounts

- Use `rust_decimal`, wrapped in our own `Amount` newtype. The rest of the code depends only
  on `Amount`, so the representation can later be swapped (for example to a scaled `i64`)
  without touching anything else.
- Arithmetic is overflow-checked.
- Output is printed with up to 4 decimal places.

## 3. Types and state machine

- **ID newtypes:** `ClientId(u16)` and `TxId(u32)`. The compiler then stops a tx ID from
  being passed where a client ID is expected.
- **`CsvRow`:** a flat struct that matches the CSV columns. `type` is parsed into a `TxType`
  enum, and `amount` is `Option<Amount>`.
- **`Transaction`:** an enum with struct-like variants, built from `CsvRow` with `TryFrom`:

  ```rust
  enum Transaction {
      Deposit    { client: ClientId, tx: TxId, amount: Amount },
      Withdrawal { client: ClientId, tx: TxId, amount: Amount },
      Dispute    { client: ClientId, tx: TxId },
      Resolve    { client: ClientId, tx: TxId },
      Chargeback { client: ClientId, tx: TxId },
  }
  ```

  Struct-like variants were chosen over `Deposit(Deposit)` because they read more clearly
  and need less code. The ID newtypes already guard against mixed-up arguments.

- **State of a stored deposit:**

  ```text
  deposit row
      │
      ▼
   Settled ──dispute──▶ Disputed ──chargeback──▶ ChargedBack (final)
      ▲                    │
      └─────resolve────────┘
  ```

  - A resolved deposit can be disputed again. The spec doesn't forbid it, and it happens in
    real life.
  - A dispute, resolve or chargeback that doesn't fit the current state is ignored. That
    includes everything after `ChargedBack`.

- **Amount on dispute, resolve or chargeback rows:** ignored. The row is processed as if the
  amount column were empty; it is not treated as a bad row.

## 4. What can be disputed

- **Only deposits.** A dispute that points to a withdrawal is ignored, like a dispute that
  points to an unknown tx.
- **The dispute's client must match the deposit's client.** Otherwise the dispute is
  ignored.
- **Why withdrawals are excluded.** The spec defines dispute, resolve and chargeback in one
  direction only, and that direction fits deposit reversals. Applied to a withdrawal, the
  rules hurt the client whose money was stolen. Worked example (deposit 100, then withdraw 30
  as tx 2):

  | Step                          | Rule applied            | available | held | total |
  |-------------------------------|-------------------------|-----------|------|-------|
  | deposit 100                   | available +100          | 100       | 0    | 100   |
  | withdraw 30 (tx 2)            | available −30           | 70        | 0    | 70    |
  | dispute tx 2                  | available −30, held +30 | 40        | 30   | 70    |
  | **ending A:** resolve tx 2    | held −30, available +30 | 70        | 0    | 70    |
  | **ending B:** chargeback tx 2 | held −30, total −30     | 40        | 0    | 40    |

  Ending A only undoes the dispute. Ending B takes the 30 from the client a second time and
  locks their account. A real withdrawal reversal would give the 30 back.

- **README wording (agreed):** "Disputes on withdrawals are ignored, because the spec's
  dispute rule would reduce the victim's available funds instead of restoring them."

## 5. Accounts

- `HashMap<ClientId, Account>` with `Account { available: Amount, held: Amount, locked: bool }`.
- `total` is not stored. It is computed as `available + held`, so it can't get out of sync.
- `available` can go negative. Example: deposit 10, withdraw 10, then dispute the deposit.
- **Locked account:** deposits and withdrawals are rejected. Disputes, resolves and
  chargebacks are still accepted, because they come from the partner and may still need to
  finish for other deposits.
- **Memory (measured with `rust_decimal` 1.43):**
  - `Decimal`: 16 bytes, aligned to 4.
  - `Account`: 36 bytes. `(u16, Account)` map entry: 40 bytes.
  - `HashMap` with all 65,536 clients: 131,072 slots (power-of-two slot count, filled at most
    7/8), so about **5.4 MB**.
  - A `Vec<Option<Account>>` indexed by client ID would be about 2.6 MB. Not needed now.

## 6. Transaction store

- Only deposits are stored, because only deposits can be disputed. Withdrawals are never
  stored.
- **Memory (measured):** a stored deposit (client, amount, state) is 20 bytes; with its `u32`
  key, 24 bytes. If all ~4.3 billion possible IDs were deposits, that's about 103 GB of raw
  data, and about 215 GB inside a `HashMap`. The worst case can't fit in memory, so the store
  is a trait.
- `trait TxStore` lives in `domain/`. The first implementation is in memory:

  ```rust
  pub struct MemoryStore {
      kept_tx_ids: Option<HashSet<TxId>>,      // None: keep every deposit
      deposits: HashMap<TxId, StoredDeposit>,  // Some(ids): keep only these
  }
  ```

  One struct with an optional filter is used instead of two store types, so no runtime enum
  is needed to pick between them.
- **Two-pass mode (files only):** a first pass over the file collects the IDs that dispute
  rows point to. The store is built with that set and keeps only those deposits. The engine
  doesn't know about it: deciding what to keep is internal to the store.
  - Results are the same as single-pass mode. A dispute that appears before its deposit is
    ignored in both modes, because when it is processed the deposit isn't stored yet.
  - Bad rows in the first pass are skipped silently. The second pass logs them, so each one
    is logged once.
  - The set of disputed IDs can also be large in the worst case (a `HashSet` of every ID is
    tens of GB). A bitmap with one bit per possible ID is a fixed 512 MB. Not built now.
- Disk-backed stores (e.g. RocksDB) are a README extension, not built now.

## 7. Architecture

- Simplified hexagonal layout. `lib.rs` holds the logic, `main.rs` is a thin CLI.
- **Readers.** Each reader gets what it needs in its constructor. The trait holds only what
  the readers share:

  ```rust
  pub trait TransactionReader {
      fn transactions(self) -> Result<impl Iterator<Item = Result<Transaction, ReadError>>>;
  }

  pub struct GenericCsvStreamReader<R: Read> { source: R }   // any Read: file, stdin, TCP
  pub struct FileOptimizedCsvReader { path: PathBuf }        // files only, two-pass
  ```

  - `fetch_disputed_ids()` is a method on `FileOptimizedCsvReader` only, not on the trait, because
    only a file can be read twice.
  - Both readers use shared CSV parsing code.
  - The reader yields `Result`, so bad rows reach the pipeline, which applies the error policy.
- **Writer:**

  ```rust
  pub trait AccountsWriter {
      fn write<'a>(&mut self, accounts: impl Iterator<Item = (&'a ClientId, &'a Account)>)
          -> Result<(), WriteError>;
  }
  ```

- **PaymentProcessingPipeline:**

  ```rust
  pub struct PaymentProcessingPipeline<R, W, S> { reader: R, writer: W, engine: PaymentsEngine<S> }

  impl<R: TransactionReader, W: AccountsWriter, S: TxStore> PaymentProcessingPipeline<R, W, S> {
      pub fn run(self) -> Result<(), PipelineError> { /* for each tx → process_row(); then write */ }
  }
  ```

  - The caller builds the engine, so the caller picks the store.
  - The per-item error policy lives in one private method, `process_row`.
  - `run` only returns errors that stop the whole run (failed read or write).
- **CLI:** `cargo run -- <file> [--mode basic|two-pass]`, parsed with `clap`.
  - The flag is optional and defaults to `basic`, so `cargo run -- transactions.csv` (the
    form the automated scoring uses) keeps working.
  - It is named `mode`, not `parser`, because parsing is the same in both modes. What
    changes is how often the file is read and which deposits the store keeps.
  - `basic`: `GenericCsvStreamReader` over the opened file, `MemoryStore` without a filter.
    One read, keeps every deposit.
  - `two-pass`: `FileOptimizedCsvReader`, `MemoryStore` filtered by the disputed IDs. Two
    reads, keeps only disputed deposits.

  ```rust
  // two-pass
  let mut reader = FileOptimizedCsvReader::new(path);
  let store = MemoryStore::only(reader.fetch_disputed_ids()?);
  // build engine with store, then PaymentProcessingPipeline::new(reader, writer, engine).run()
  ```

  - The scorer only runs the default. On very large files `basic` uses more memory; the
    README points reviewers to `--mode two-pass`.

- **Async:** only the sync path is built now. A later `run_async` would be a second `impl`
  block on the same `PaymentProcessingPipeline`, with `AsyncTransactionReader` /
  `AsyncAccountsWriter` bounds, behind an `async` cargo feature. The engine works for both,
  because `process` never waits on I/O.
- **Directory layout:**

  ```text
  src/
    lib.rs
    main.rs            // CLI: parse args, build reader/store/writer, run pipeline
    pipeline.rs        // PaymentProcessingPipeline + TransactionReader / AccountsWriter traits
    domain/
      types.rs         // ClientId, TxId, Amount
      transaction.rs   // Transaction enum, deposit state
      account.rs
      engine.rs        // PaymentsEngine
      tx_store.rs      // trait TxStore
      error.rs
    input/
      csv_row.rs       // CsvRow + TryFrom<CsvRow> for Transaction
      csv_stream_reader.rs
      csv_file_reader.rs
    output/
      csv_writer.rs
    storage/
      memory_store.rs
  ```

## 8. Concurrent streams

- Streams are assumed independent: each one gets its own pipeline, engine and store, so
  nothing is shared and nothing needs a lock.
- The memory figures above are per connection. Accounts top out around 5 MB, so the
  transaction store is what limits how many streams fit.
- If streams ever shared clients, the work would need splitting by client ID, or the engine
  would need to sit behind a lock.
- The task's "thousands of concurrent TCP streams" are still finite CSVs: each connection
  sends rows, closes, and gets the accounts back. The hint is about concurrency and memory
  per connection, not real-time latency.

## 9. Files vs streams (README notes, not built)

- **Files (batch):** finite and replayable, so a crashed run can restart and a two-pass
  approach works. Only the final state matters, so throughput is what counts.
- **Real-time streams:**
  - Latency matters, and the output changes shape: a reply after each transaction instead of
    all accounts at the end.
  - A raw stream can't be replayed, so the state must be saved to disk or a crash loses it.
  - Unbounded: the deposit store needs a limit, such as a dispute window (card networks use
    roughly 120 days).

## 10. Errors and logging

- **Bad rows** are logged to stderr and skipped. Bad rows include:
  - rows that can't be parsed;
  - deposits or withdrawals without an amount;
  - zero or negative amounts;
  - amounts with more than 4 decimal places (rejected, not rounded).

  The run continues after a bad row. Failed reads or writes stop the run.
- **Rejected transactions** (e.g. withdrawal with too little money, action on a locked
  account) leave the account unchanged.
- **Logging:** `tracing` + `tracing-subscriber`, written to stderr, level set by `RUST_LOG`.
  stdout carries only the CSV result, because the automated scoring compares it exactly.
  - Skipped rows: `warn`.
  - Rejected transactions: `info` or `debug`.
- **Error types:**
  - The library defines its errors as enums with `thiserror`: the domain error `TxError`,
    and likewise `ReadError`, `WriteError` and `PipelineError`. Callers that embed the crate
    can match on each case.
  - The CLI (`main.rs`) uses `anyhow` to add context (e.g. which file failed to open) and to
    print the error and exit non-zero.

## 11. Duplicate tx IDs

- The spec says IDs are globally unique. We rely on that, so both store modes give the same
  result.
- **Best-effort check:** the engine rejects a deposit whose ID is already in the store, and
  its balance is not credited. This stops a repeated ID from overwriting a stored deposit's
  state (e.g. turning `Disputed` back into `Settled`).
- **Known gaps (README):**
  - In two-pass mode, deposits nobody disputes aren't stored, so duplicates of them aren't
    caught.
  - Withdrawals are never stored, so a deposit reusing a withdrawal's ID isn't caught.
- **Production approach (README):**
  - Track every deposit and withdrawal ID. Dispute, resolve and chargeback rows point to
    existing IDs and don't add new ones.
  - A withdrawal that fails for lack of funds still marks its ID as used, so a resent row
    can't succeed later.
  - Use a compressed bitmap such as Roaring (memory grows with the IDs actually seen; about
    3 MB for 1 million random IDs, estimated), or one shared check across all streams, such
    as a database unique constraint. A plain bitmap (512 MB per connection) is too large for
    thousands of connections.
  - For files, a separate cleaning step before processing also works.

## 12. Testing

- **Unit tests for the engine (state machine).** Normal flows for all five transaction
  types, plus the edge cases that carry our decisions:
  - a dispute pointing to an unknown tx, a withdrawal, or another client's deposit is
    ignored;
  - a resolve or chargeback on a deposit that isn't disputed is ignored;
  - a second dispute on an already disputed deposit is ignored; a dispute after a resolve
    works;
  - anything after a chargeback is ignored;
  - a chargeback locks the account; a locked account rejects deposits and withdrawals but
    still processes disputes, resolves and chargebacks;
  - a withdrawal with too little money changes nothing;
  - `available` can go negative after a dispute.
- **Unit tests for parsing (`CsvRow` → `Transaction`):** spaces, a missing amount, more than
  4 decimal places, zero and negative amounts, an unknown type, an amount on a dispute row
  (ignored).
- **Unit tests for the store:** the filter keeps only the listed IDs; a duplicate ID is
  rejected.
- **CLI integration tests** run the real binary with `assert_cmd`:
  - every sample file runs in both `--mode basic` and `--mode two-pass`, and both outputs
    must equal the expected file, which also proves the two modes agree;
  - stdout holds only the CSV, also when the input has bad rows;
  - a missing file or wrong arguments give a non-zero exit code.
- **Sample data:** `tests/data/<name>.csv` with `tests/data/<name>.expected.csv`, in a few
  sizes, all small enough to check by hand or with AI.
- **Comparing output:** row order doesn't matter, and `1.5` must equal `1.5000`. Tests parse
  the output CSV and compare sorted rows, with amounts compared as decimals.
- **Embedding test** (`tests/embedding.rs`): uses only the public library API, without the
  binary. The input is a CSV held in memory (`GenericCsvStreamReader` over a `&[u8]`); the
  output goes to a temp file (`tempfile`), which is then checked. Proves the crate can be
  embedded.
- **Later, not now:** a `proptest` property test comparing both modes on random sequences;
  running several embedded pipelines on threads.

## 13. Dependencies

- `csv`, `serde` (derive), `rust_decimal` (with serde support), `tracing`,
  `tracing-subscriber` (with `env-filter`), `thiserror`, `anyhow`, `clap` (derive).
- Dev: `assert_cmd`, `tempfile`.
- Later, only if needed: `roaring`, `proptest`, and `futures` / `tokio` behind the `async`
  feature.
