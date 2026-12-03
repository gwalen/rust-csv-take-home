# Implementation plan

This plan builds the toy payments engine in 11 steps, from the inner domain types out to the CLI.
Each step leaves the crate building with green tests.

Inputs:

- the task: `docs-prv/Rust_Coding_Challenge.md`;
- the design decisions: `docs/brainstorm_result.md` (cited below as "BR §n");
- the README, which is already written. The code must match what it promises.
  Step 11 checks this.

Current state: the crate comes straight from `cargo new` (edition 2024, no dependencies,
hello-world `main.rs`). Toolchain: rustc 1.97.1.

## Ground rules for every step

- A step is done when all four commands pass:

  ```sh
  cargo build
  cargo test
  cargo clippy --all-targets -- -D warnings
  cargo fmt --check
  ```

- `#![forbid(unsafe_code)]` goes in both `lib.rs` and `main.rs`.
- No `unwrap`, `expect` or `panic!` outside tests. There is one exception, `Account::total`,
  described in step 2, and it must have a comment saying why it can't fail.
- stdout carries only the result CSV. Anything else written to stdout breaks automated scoring.
  All diagnostics go through `tracing`, which writes to stderr.
- Commits happen only when the user asks. The "commit point" lines below are suggestions.

## Step overview

| Step | Builds                                    | Main files                                      |
|------|-------------------------------------------|-------------------------------------------------|
| 1    | Dependencies, module tree, ID and amount types | `Cargo.toml`, `lib.rs`, `domain/types.rs`  |
| 2    | Transactions, deposit states, accounts, `TxError` | `domain/transaction.rs`, `account.rs`, `error.rs` |
| 3    | `TxStore` trait and `MemoryStore`          | `domain/tx_store.rs`, `storage/memory_store.rs` |
| 4    | `PaymentsEngine`                           | `domain/engine.rs`                              |
| 5    | `CsvRow` → `Transaction`, `RowError`       | `input/csv_row.rs`, `input/errors.rs`           |
| 6    | Ports: reader/writer traits and their errors | `pipeline.rs` (traits only), `errors.rs`      |
| 7    | CSV readers                                | `input/csv_parse.rs`, `csv_generic_stream_reader.rs`, `csv_file_optimized_reader.rs` |
| 8    | CSV writer                                 | `output/csv_writer.rs`                          |
| 9    | `PaymentProcessingPipeline`                | `pipeline.rs`                                   |
| 10   | CLI                                        | `main.rs`                                       |
| 11   | Sample data, integration tests, README check | `tests/`                                      |

Steps 1–4 are the domain. They know nothing about CSV, files or logging, so they can be fully
tested before any I/O exists.

---

## Step 1: dependencies, module tree, base types

### Cargo.toml

```toml
[dependencies]
anyhow = "1"
clap = { version = "4", features = ["derive"] }
csv = "1"
rust_decimal = { version = "1.43", features = ["serde", "serde-str"] }
serde = { version = "1", features = ["derive"] }
thiserror = "2"
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter"] }

[dev-dependencies]
assert_cmd = "2"
tempfile = "3"
```

Use `cargo add` so the versions are the latest compatible ones. `rust_decimal` must stay at
1.43 or newer, because the memory figures in BR §5 and the README were measured on 1.43.

### Module tree

Create the layout from BR §7 with empty modules, so later steps only fill files in:

```text
src/
  lib.rs             // pub mod domain, input, output, storage, pipeline, errors; re-exports
  main.rs
  pipeline.rs        // PaymentProcessingPipeline + TransactionReader / AccountsWriter traits
  errors.rs          // ReadError, WriteError, PipelineError
  domain/{mod.rs, types.rs, transaction.rs, account.rs, engine.rs, tx_store.rs, error.rs}
  input/{mod.rs, csv_row.rs, errors.rs, csv_parse.rs, csv_generic_stream_reader.rs, csv_file_optimized_reader.rs}
  output/{mod.rs, csv_writer.rs}
  storage/{mod.rs, memory_store.rs}
```

Three files are not listed in BR §7:

- `input/csv_parse.rs` holds the parsing loop that both readers share (BR §7: "Both readers use
  shared CSV parsing code"). Step 7 describes it.
- `input/errors.rs` holds `RowError`, the errors of the input module. Step 5 describes it.
- `errors.rs` holds the errors of the reader and writer ports and of the pipeline. Step 6
  describes it.

`lib.rs` re-exports the types an embedder needs at the crate root. The README's library example
uses them unqualified: `GenericCsvStreamReader`, `CsvAccountsWriter`, `PaymentsEngine`,
`MemoryStore`, `PaymentProcessingPipeline`.

### domain/types.rs

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClientId(pub u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TxId(pub u32);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Amount(Decimal);

/// Amount of a deposit or withdrawal: positive, with at most 4 decimal places.
pub struct TxAmount(Amount);
```

`Amount` is a general signed value, because `available` can go negative (BR §5). The rules that
apply only to the amount of a deposit or withdrawal ("must be positive", "at most 4 decimal
places") belong to `TxAmount`. `TxAmount::new(Amount)` checks them and is the only way to build
one, so `Transaction` can't carry an invalid amount, whoever builds it: the CSV reader, another
reader, or a direct library caller. `From<TxAmount> for Amount` gives the value back.

`Amount` exposes only what the rest of the code needs, so the representation can be swapped
later (BR §2):

- `checked_add` and `checked_sub`, both returning `Option<Amount>`. They call `Decimal`'s own
  `checked_add` and `checked_sub`, which return `None` only on overflow. Digits that don't fit
  in 96 bits are rounded (`Decimal::MAX + 0.4` gives `Decimal::MAX`). Real balances never get
  near that size;
- `ZERO`, `is_positive()`, `decimal_places()`;
- a `FromStr` impl that parses the exact value or fails, never rounds: it drops trailing
  fractional zeros, then calls `Decimal::from_str_exact`. Like `Decimal`, it accepts `_` as a
  digit separator, so `1_000` is 1000. `TxAmount`'s `FromStr` uses it, then calls
  `TxAmount::new`;
- a `Display` impl that prints at most 4 decimal places: `round_dp(4)` then `normalize()`,
  so `1.5000` prints as `1.5`. Watch for negative zero. `normalize()` must not let `-0` print
  as `-0`; add a test.

There is no `+` or `-` operator on `Amount`, so unchecked arithmetic can't be written by mistake.

The ID and amount types are not deserialized directly. The CSV row keeps its fields as text and
parses them itself (step 5). The `serde-str` feature is still needed by the integration-test
helper (step 11), which deserializes output amounts as `Decimal`: with only `serde`, `Decimal`
calls `deserialize_any`, the `csv` crate infers an `f64`, and long amounts lose digits.

### Tests

- `Display`: `1.5` → `"1.5"`, `1.0000` → `"1"`, `-2.25` → `"-2.25"`, zero → `"0"`.
- `checked_add` returns `None` on overflow (`Decimal::MAX` plus 1).
- `TxAmount` rejects `0`, `-1`, `1.23456` and `1.00001`, accepts `1.2345`, and accepts `1`
  followed by 30 zeros after the point.
- A `TxAmount` text that `Decimal::from_str` would round (`Decimal::MAX` followed by `.00001`)
  is rejected.

Commit point: "Add domain base types".

---

## Step 2: transactions, deposit states, accounts, errors

### domain/transaction.rs

The `Transaction` enum from BR §3, plus what the store keeps per deposit:

```rust
pub enum DepositState { Settled, Disputed, ChargedBack }

pub struct StoredDeposit {
    pub client: ClientId,
    pub amount: Amount,
    pub state: DepositState,
}
```

A stored deposit is 20 bytes (BR §6). Don't add fields to it without remeasuring and updating
the README.

### domain/account.rs

```rust
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Account {
    available: Amount,
    held: Amount,
    locked: bool,
}
```

- The fields are private. Getters are public: `available()`, `held()`, `locked()`, `total()`.
- Setters are `pub(crate)`, because only the engine may change an account.
- `total()` is computed as `available + held`; it is never stored (BR §5).
- `total()` uses `checked_add` plus an `expect`. This is the one allowed `expect`. It can't fire
  because the engine keeps an invariant: **`available + held` always fits.** Every engine
  method checks that `available.checked_add(held)` returns `Some` for the new balances before
  it writes them (step 4). `total()` makes the same call on the same values, so it can't fail.
  The check is needed on every change, not only on deposits: `Decimal` rounds, so a dispute can
  raise `held` without lowering `available` by the same amount when the balance is near
  `Decimal::MAX`.

  Put this reasoning in a comment next to the `expect`.

### domain/error.rs

`TxError` (thiserror), one variant per reason the engine refuses a transaction. Every variant
names the `tx` so the log line is useful.

| Variant                              | When                                                    |
|--------------------------------------|---------------------------------------------------------|
| `AccountLocked { client, tx }`       | Deposit or withdrawal on a locked account               |
| `InsufficientFunds { client, tx }`   | Withdrawal larger than `available`                      |
| `DuplicateTx { tx }`                 | Deposit whose ID is already in the store (BR §11)       |
| `UnknownTx { tx }`                   | Dispute/resolve/chargeback for a tx not in the store    |
| `ClientMismatch { tx, client }`      | The row's client doesn't own the deposit (BR §4)        |
| `InvalidState { tx, state, action }` | e.g. resolve on a `Settled` deposit, anything after `ChargedBack` |
| `Overflow { tx }`                    | Checked arithmetic failed                               |

`UnknownTx` covers two cases with one variant: the tx doesn't exist, and the tx was a withdrawal.
Withdrawals are never stored (BR §6), so the engine can't tell them apart. That's fine, because
both are ignored the same way.

### Tests

- A default `Account` has zero balances, is unlocked and has a total of zero.

Commit point: "Add transaction, account and error types".

---

## Step 3: TxStore trait and MemoryStore

### domain/tx_store.rs

```rust
pub trait TxStore {
    /// Stores a new deposit. Fails if the ID is already stored.
    /// A store may decide not to keep the deposit; that still returns Ok.
    fn insert(&mut self, tx: TxId, deposit: StoredDeposit) -> Result<(), DuplicateTx>;

    fn get_mut(&mut self, tx: TxId) -> Option<&mut StoredDeposit>;
}
```

`DuplicateTx` is a small error struct in this file. The engine maps it to
`TxError::DuplicateTx`.

The doc comment on `insert` matters. It is the only place that tells the engine a store may
filter deposits. The engine must not rely on `get_mut` finding a deposit it inserted.

### storage/memory_store.rs

The struct from BR §6:

```rust
#[derive(Default)]
pub struct MemoryStore {
    kept_tx_ids: Option<HashSet<TxId>>,      // None: keep every deposit
    deposits: HashMap<TxId, StoredDeposit>,  // Some(ids): keep only these
}

impl MemoryStore {
    pub fn only(kept_tx_ids: HashSet<TxId>) -> Self { ... }
}
```

`insert` does three things, in this order:

1. If the ID is already in `deposits`, return `DuplicateTx`.
2. If `kept_tx_ids` is `Some` and doesn't contain the ID, return `Ok` without storing.
3. Otherwise store the deposit.

### Tests (BR §12)

- Without a filter, every inserted deposit can be fetched.
- With `only({1})`, deposit 1 is kept and deposit 2 is not.
- A second insert with the same ID returns `DuplicateTx`, and the first deposit's state is
  unchanged.

Commit point: "Add TxStore and in-memory store".

---

## Step 4: PaymentsEngine

This is the core of the task. It has the most tests.

### domain/engine.rs

```rust
pub struct PaymentsEngine<S: TxStore> {
    accounts: HashMap<ClientId, Account>,
    store: S,
}

impl<S: TxStore> PaymentsEngine<S> {
    pub fn new(store: S) -> Self;
    pub fn process(&mut self, transaction: Transaction) -> Result<(), TxError>;
    pub fn accounts(&self) -> impl Iterator<Item = (&ClientId, &Account)>;
}
```

`process` matches on the enum and calls one private method per transaction type.

**Every method checks everything first and changes state last.** A rejected transaction must
leave both the account and the store unchanged. So each method computes the new balances with
checked arithmetic, checks that the new total (`available + held`) fits, returns early on any
error, and only then writes. The total check is one private function, `check_total_fits`; it
returns `Overflow` when the total doesn't fit.

`process` turns the `TxAmount` of a deposit or withdrawal into an `Amount`. The engine doesn't
check positivity or precision again, because `TxAmount` already guarantees them.

### Rules per transaction

**Deposit:**

1. Get or create the account.
2. If it is locked: `AccountLocked`.
3. Compute the new `available` and the new total, both checked. On failure: `Overflow`.
4. `store.insert(...)` with state `Settled`. On failure: `DuplicateTx`.
5. Write the new `available`.

Step 4 comes after all the checks that can fail, and step 5 can't fail, so a rejected deposit
is never stored.

**Withdrawal:**

1. Get or create the account. See decision 1 at the end.
2. If it is locked: `AccountLocked`.
3. If `available < amount`: `InsufficientFunds`.
4. Subtract (checked), check the new total, and write. The withdrawal is not stored.

**Dispute:**

1. `store.get_mut(tx)`. If missing: `UnknownTx`.
2. If the deposit's client differs from the row's client: `ClientMismatch`.
3. If the state is not `Settled`: `InvalidState`.
4. `available −= amount`, `held += amount`, both checked, then the total check. Then the state
   becomes `Disputed`.

The account lock is not checked here. A locked account still accepts disputes, resolves and
chargebacks (BR §5).

**Resolve:** the same lookup and client check. The state must be `Disputed`. Then
`held −= amount`, `available += amount`, and the state becomes `Settled`.

**Chargeback:** the same lookup and client check. The state must be `Disputed`. Then
`held −= amount`, `locked = true`, and the state becomes `ChargedBack`.

For dispute, resolve and chargeback the account always exists, because the deposit that
created it is in the store. Still use a lookup that can't panic. If the account is somehow
missing, return `UnknownTx` rather than `expect`.

Borrowing: `self.accounts` and `self.store` are separate fields, so a method can hold
`&mut Account` and `&mut StoredDeposit` at the same time. Access the fields directly; don't go
through `&mut self` helper methods while holding one of them.

### Tests (BR §12)

Write a small helper so each test reads like the CSV it stands for:

```rust
fn process_transactions(transactions: &[Transaction]) -> PaymentsEngine<MemoryStore>;  // ignores Err results
```

Each test then checks `available`, `held`, `total` and `locked` for each client.

Normal flows:

- deposit; deposit then withdrawal;
- deposit, dispute → funds move to held, total unchanged;
- deposit, dispute, resolve → back to available;
- deposit, dispute, chargeback → held and total drop, account locked;
- the task's own example (5 rows, 2 clients).

Edge cases, one test each:

- a dispute pointing to an unknown tx, to a withdrawal, or to another client's deposit is
  ignored;
- a resolve or chargeback on a deposit that isn't disputed is ignored;
- a second dispute on a disputed deposit is ignored;
- dispute, resolve, dispute again → disputed again (BR §3);
- after a chargeback, dispute/resolve/chargeback on that tx are all ignored;
- a locked account rejects deposits and withdrawals;
- a locked account still processes a dispute, a resolve and a chargeback on another of its
  deposits;
- a withdrawal larger than `available` changes nothing; withdrawing exactly `available` works;
- deposit 10, withdraw 10, dispute the deposit → `available` is −10, `held` 10, total 0;
- a duplicate deposit ID is rejected and its amount is not credited;
- a deposit that would overflow is rejected and leaves the account unchanged;
- deposit `Decimal::MAX`, deposit `0.4` twice, dispute both: `Decimal` rounds, so each dispute
  raises `held` without lowering `available`. The second dispute would push the total past
  `Decimal::MAX`, so it is rejected with `Overflow` and `total()` still works.

For the "ignored" cases, also assert which `TxError` variant `process` returned. That proves the
row was rejected for the intended reason, not by accident.

Commit point: "Add payments engine".

---

## Step 5: CsvRow → Transaction

### input/csv_row.rs

```rust
#[derive(Deserialize)]
pub struct CsvRow<'a> {
    #[serde(rename = "type")]
    pub tx_type: &'a str,
    pub client: &'a str,
    pub tx: &'a str,
    pub amount: Option<&'a str>,
}

impl TryFrom<CsvRow<'_>> for Transaction {
    type Error = RowError;
    ...
}
```

The fields are untrimmed text borrowed from the reader's record, so no row allocates. Serde
still maps them to columns by header name. `TryFrom` trims each field, then parses it:

- `client` and `tx` as `u16` and `u32`;
- `type` by matching the names in any case, with `eq_ignore_ascii_case`, so no row
  allocates (decision 4);
- `amount` with `TxAmount`'s `FromStr`, only for deposits and withdrawals. For dispute,
  resolve and chargeback the amount text is dropped without being parsed (BR §3), so
  `dispute,1,1,abc` is a plain dispute.

A dispute row may have no amount column at all (`dispute,1,1`) or an empty one
(`dispute,1,1,`):

- `flexible(true)` on the reader (step 7) lets a row have fewer fields than the header.
- `amount: Option<&str>` becomes `None` when the field is missing or empty, because serde
  treats a missing `Option` field as `None`. A blank amount (`"  "`) is trimmed to empty and
  counts as missing too.

### input/errors.rs

`RowError` (thiserror) lists why a row is bad:

- `ExtraFields`: the row has more fields than the header (step 7 checks it);
- `UnknownType`, `InvalidClient`, `InvalidTx`: a field that doesn't parse;
- `MissingAmount`: deposit or withdrawal without an amount;
- `InvalidAmount(TxAmountError)`: an amount that isn't an exact number, is zero or negative,
  or has more than 4 decimal places. Rejected, not rounded (BR §10).

### Tests (BR §12)

These test `TryFrom` directly with a built `CsvRow`. Whitespace is tested in step 7, through
the reader. The amount rules themselves are tested on `TxAmount` in step 1.

- each of the five types converts to the matching variant, and a dispute with an amount
  converts to a plain `Dispute`;
- a deposit without an amount and a withdrawal with a blank one → `MissingAmount`;
- a deposit of `-1` → `InvalidAmount(NonPositive)`;
- `Deposit`, `DEPOSIT`, `ChargeBack` and other case variants convert to the matching variant
  (decision 4);
- an unknown word → `UnknownType`, holding the original text.

Commit point: "Add CSV row conversion".

---

## Step 6: ports (reader and writer traits)

Defining the traits before their implementations keeps steps 7 and 8 independent of each other.

### pipeline.rs (this step adds the traits only)

```rust
pub trait TransactionReader {
    fn transactions(self) -> impl Iterator<Item = Result<Transaction, ReadError>>;
}

pub trait AccountsWriter {
    fn write<'a>(&mut self, accounts: impl Iterator<Item = (&'a ClientId, &'a Account)>)
        -> Result<(), WriteError>;
}
```

Return-position `impl Trait` in a trait works on the current toolchain.

### errors.rs

The errors of the ports and the pipeline, all with thiserror:

```rust
pub enum ReadError {
    BadRow { line: u64, reason: String },  // the pipeline logs it and continues
    Io(#[from] std::io::Error),            // the pipeline stops the run
}

pub enum WriteError { Io(#[from] std::io::Error) }

pub enum PipelineError {
    Read(#[from] ReadError),
    Write(#[from] WriteError),
}
```

BR §10 names these errors but doesn't place them. They get their own file, so `pipeline.rs`
holds only the traits and the `PaymentProcessingPipeline`.

Two error types stay elsewhere:

- `TxError` stays in `domain/error.rs`, because only the domain produces it.
- `RowError` (step 5) stays in `input/errors.rs`, because it never leaves the input module.
  The readers turn it into `ReadError::BadRow`.

`ReadError` deliberately has one fatal variant and one per-row variant. That split is how the
pipeline knows whether to continue (BR §10).

Commit point: none, this step is small. Fold it into step 7.

---

## Step 7: CSV readers

### input/csv_parse.rs (shared)

One iterator struct, `CsvTransactions<R>`, is used by both readers. `CsvTransactions::new(source)`
builds the `csv` reader the same way for both (`flexible(true)`, `trim(Trim::Headers)`) and
reads nothing. The `csv` reader reads the header row itself on the first `read_record` and
caches it. The header is not validated: a wrong header name, or a header that isn't valid
UTF-8, makes every row a `BadRow`. An I/O error while reading the header comes out of
`read_record` as `ReadError::Io`. The iterator yields `Result<Transaction, ReadError>` items:

- It reads into one reused `StringRecord` with `read_record`, so no allocation happens per row.
  `Trim::Headers` trims only the header row: in `csv` 1.4, `Trim::All` rebuilds the record for
  every row. The fields are trimmed as borrowed slices during conversion instead (step 5).
- It rejects a record with more fields than the header as `RowError::ExtraFields`. Without
  this check, deserialization stops at the last header, so `deposit,1,7,10,25` would credit
  10. A record with fewer fields is still allowed, so the amount can be left out.
- It gets the header from `csv_reader.headers()`, which returns the cached row without I/O,
  deserializes with `record.deserialize::<CsvRow>(Some(headers))`, then converts with
  `Transaction::try_from`.
- It gets the line number from `record.position()`, for the `BadRow` log line.
- It maps errors like this:

  | Source                                  | Becomes        |
  |-----------------------------------------|----------------|
  | `csv::ErrorKind::Io`                     | `ReadError::Io` |
  | Any other `csv` error (deserialize, UTF-8) | `ReadError::BadRow` |
  | `RowError`                              | `ReadError::BadRow` |

`csv::Reader` buffers internally, so the source doesn't need a `BufReader`.

### input/csv_generic_stream_reader.rs

```rust
pub struct GenericCsvStreamReader<R: Read> { source: R }
```

Its `transactions` returns `CsvTransactions::new(self.source)`. It reads once and
never seeks.

### input/csv_file_optimized_reader.rs

```rust
pub struct FileOptimizedCsvReader { transactions_file: File }

impl FileOptimizedCsvReader {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self>;
    pub fn fetch_disputed_ids(&self) -> Result<HashSet<TxId>, ReadError>;
}
```

- `open` opens the file once and refuses anything that isn't a regular file (a pipe, FIFO
  or `/dev/stdin` fed by a pipe) with an `InvalidInput` error, because such a source can't be
  read twice. Opening the path twice would also break `/dev/stdin` redirected from a file,
  since both opens share one file offset on macOS.
- `fetch_disputed_ids` reads the file, runs the same parser, and collects the `tx` of every
  `Dispute`. It skips bad rows silently (BR §6) but returns `Io` errors. At the end it rewinds
  the file to the start for the second pass.
- Resolves and chargebacks don't need collecting. They only act on a deposit that was
  disputed first, and that deposit's ID is already in the set.
- `transactions` returns `CsvTransactions::new(self.transactions_file)`, like the stream
  reader. This second pass is the one whose bad rows get logged.

### Tests

These use in-memory input (`&[u8]`) for the stream reader, and `tempfile` for the file reader.

- Rows with spaces around every field, and around the header names, parse (BR §1).
- `dispute,1,1` (no trailing comma) and `dispute,1,1,` both parse.
- `dispute,1,1,abc` parses as a dispute; the amount is not parsed.
- `deposit,1,7,10,25` under a four-column header gives `BadRow`.
- An unknown type gives `BadRow`, and the rows after it still come through.
- The `BadRow` line number points at the bad row.
- `fetch_disputed_ids` on a file with disputes on tx 3 and tx 7 returns `{3, 7}`, and ignores a bad
  row in between.
- A header-only file yields no transactions.

Commit point: "Add CSV readers".

---

## Step 8: CSV writer

### output/csv_writer.rs

```rust
pub struct CsvAccountsWriter<W: Write> { inner: csv::Writer<W> }
```

It writes the header `client,available,held,total,locked`, one row per account, then flushes.
The header is written explicitly from a constant, with the `csv` writer's automatic headers
turned off (`has_headers(false)`). Automatic headers are written only with the first row, so
an input without accounts would print nothing.
Amounts go through `Amount`'s `Display`, so they print with at most 4 decimal places.

Use a private `#[derive(Serialize)]` row struct with string-typed amount fields, so the
formatting stays in `Amount::Display` and nowhere else.

Row order is whatever the iterator gives. The task says order doesn't matter, and the tests
sort before comparing.

### Tests

- Writing two accounts into a `Vec<u8>` gives the expected text exactly, including the header
  and `true`/`false` for `locked`.
- A negative `available` is printed with its sign.

Commit point: "Add CSV writer".

---

## Step 9: PaymentProcessingPipeline

### pipeline.rs

```rust
pub struct PaymentProcessingPipeline<R, W, S> { reader: R, writer: W, engine: PaymentsEngine<S> }

impl<R: TransactionReader, W: AccountsWriter, S: TxStore> PaymentProcessingPipeline<R, W, S> {
    pub fn new(reader: R, writer: W, engine: PaymentsEngine<S>) -> Self;
    pub fn run(self) -> Result<(), PipelineError>;
    fn process_row(
        engine: &mut PaymentsEngine<S>,
        parsed_row: Result<Transaction, ReadError>,
    ) -> Result<(), ReadError>;
}
```

`run` gets the iterator, calls `process_row` for each `parsed_row`, and then writes
`engine.accounts()`.

`process_row` is the only place with the per-item error policy (BR §7, §10):

| `parsed_row`                 | Action                                    |
|------------------------------|-------------------------------------------|
| `Ok(tx)`, engine returns `Ok` | nothing                                   |
| `Ok(tx)`, engine returns `TxError` | `tracing::info!`, continue           |
| `Err(ReadError::BadRow)`     | `tracing::warn!` with line and reason, continue |
| `Err(ReadError::Io)`         | return the error, which stops the run     |

Borrowing: `run` takes `self`, so destructure it first
(`let PaymentProcessingPipeline { reader, mut writer, mut engine } = self;`) and pass the
engine into the loop. That way the reader is consumed and the engine stays mutable without
fighting the borrow checker. If that makes `process_row` awkward as a method, make it a free
function taking `&mut PaymentsEngine<S>`; the rule "one private place for the policy" is what
matters.

### Tests

These use test doubles: a reader built from a `Vec<Result<Transaction, ReadError>>`, and a
writer that records the accounts it received.

- A `BadRow` in the middle is skipped, and the rows after it are applied.
- An `Io` error stops the run, returns `PipelineError::Read`, and nothing is written.
- A rejected transaction doesn't stop the run.

Commit point: "Add pipeline".

---

## Step 10: CLI

### main.rs

```rust
#[derive(Parser)]
struct CliArgs {
    transactions_path: PathBuf,
    #[arg(long, value_enum, default_value_t = ProcessingMode::Basic)]
    mode: ProcessingMode,
}

#[derive(Clone, Copy, ValueEnum)]
enum ProcessingMode { Basic, TwoPass }   // clap spells it `two-pass`
```

`main` returns `anyhow::Result<()>`:

1. Set up `tracing_subscriber::fmt()` with `.with_writer(std::io::stderr)`, `.with_ansi(false)`
   and an `EnvFilter` read from `RUST_LOG`. Default to `warn` when it is unset. See decision 3
   at the end. Logs carry no colour codes, even on a terminal.
2. Parse the arguments.
3. Build the writer: `CsvAccountsWriter::new(io::stdout().lock())`.
4. Build the reader and store for the mode, then run the pipeline:
   - `basic`: `File::open(transactions_path)` with `.with_context(|| format!("cannot open {}", ...))`,
     then `GenericCsvStreamReader` and `MemoryStore::default()`.
   - `two-pass`: `FileOptimizedCsvReader::open(transactions_path)` with the same "cannot open"
     context, then `MemoryStore::only(reader.fetch_disputed_ids()?)`, again with context.

The two branches have different reader types, so each branch builds and runs its own
`PaymentProcessingPipeline`. Don't box the reader to share code; two short branches are
clearer.

anyhow prints the error chain to stderr and exits with code 1 when `main` returns `Err`.

### Manual check

```sh
cargo run -- tests/data/spec_example.csv
cargo run -- tests/data/spec_example.csv --mode two-pass
cargo run -- missing.csv; echo $?     # error on stderr, exit code 1
```

Commit point: "Add CLI".

---

## Step 11: sample data, integration tests, README check

### Sample data (`tests/data/`)

Each case is a pair: `<name>.csv` and `<name>.expected.csv`. Work every expected file out by
hand from the rules in step 4, before running the binary on it. The expected files are the
independent check; generating them from the program would prove nothing.

| Name                       | Covers                                                        |
|----------------------------|---------------------------------------------------------------|
| `spec_example`             | The task's example, copied exactly, spaces included           |
| `dispute_resolve`          | Dispute, resolve, dispute again                               |
| `chargeback_locks`         | Chargeback, then a deposit and a withdrawal that are rejected |
| `ignored_references`       | Disputes on an unknown tx, a withdrawal, another client's deposit; resolve/chargeback on an undisputed tx |
| `negative_available`       | Deposit 10, withdraw 10, dispute the deposit                  |
| `insufficient_funds`       | A failed withdrawal leaves the balance unchanged              |
| `bad_rows`                 | Unknown type, missing amount, 5 decimal places, zero and negative amounts, a garbage line, a row with more fields than the header |
| `precision_and_whitespace` | Amounts with 0–4 decimal places, extra spaces, missing trailing amount column |
| `type_case`                | All five types in mixed and upper case                        |
| `mixed_clients`            | A few clients interleaved out of order, around 30 rows        |
| `header_only`              | No transactions: the output is the header line alone          |

### tests/common/mod.rs

A helper that parses a CSV output into rows sorted by client, with amounts parsed as `Decimal`.
Comparing those rows makes `1.5` equal to `1.5000` and ignores row order (BR §12).

### tests/cli.rs (assert_cmd)

- For every pair in `tests/data/`, run the binary with `--mode basic` and with
  `--mode two-pass`. Both outputs must equal the expected file. Write it as one loop over the
  directory, so a new pair is picked up without new code.
- Run once without `--mode`, to prove `cargo run -- file.csv` (the scorer's form) works.
- On `bad_rows`: stdout parses as a valid accounts CSV, and stderr is not empty and holds no
  ANSI escape byte (`\x1b`).
- On `header_only`: stdout is exactly the header line. The loop above can't catch a missing
  header, because an empty output parses to the same empty list of rows.
- A missing file exits non-zero. No arguments exits non-zero. An unknown `--mode` exits
  non-zero.
- `--mode two-pass` on `/dev/stdin` fed by a pipe exits non-zero, and on `/dev/stdin`
  redirected from a file gives the expected accounts (Unix only).

### tests/embedding.rs

The README's library example, run as-is: `GenericCsvStreamReader` over a `&[u8]`,
`CsvAccountsWriter` over a `tempfile`, `MemoryStore::default()`. Then read the temp file and
compare it with the helper. This test uses only the public API, which proves the crate can be
embedded.

### README check

Go through the README section by section and confirm each claim against the code:

- The usage commands and `--mode` values work as shown.
- The type and function names in the Design and library sections exist and are public.
- The test list under Testing matches tests that exist.
- The memory figures still hold. Check them with a throwaway test that prints
  `size_of::<Account>()`, `size_of::<(ClientId, Account)>()` and
  `size_of::<(TxId, StoredDeposit)>()`. Expect 36, 40 and 24. Delete the test afterwards,
  because asserting sizes would break on a dependency upgrade.

If code and README disagree, ask the user which one to change.

Two README additions are already known:

- The source layout block lists `pipeline.rs` but not `errors.rs`. Add an `errors.rs` line.
- Add the decisions from [Decisions made during planning](#decisions-made-during-planning):
  1, 2 and 4 under Assumptions, 3 under Usage.

### Final check

```sh
cargo build --release
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

Commit point: "Add sample data and integration tests".

---

## Decisions made during planning

The brainstorm didn't settle these. They were agreed with the user after the first draft of
this plan.

1. **Which rows create an account?**
   The task says "if a client doesn't exist create a new record", but not which rows count.
   **Decision:** deposits and withdrawals create the account, even when they are rejected. A
   withdrawal by a new client therefore produces an all-zero row in the output.
   Dispute, resolve and chargeback never create one. They only act on a deposit whose client
   must match, and that deposit already created the account.

2. **Trailing zeros past 4 places, e.g. `1.00000`.**
   The value has 4 or fewer significant decimal places, but the text has 5.
   **Decision:** accept it. Strip trailing fractional zeros from the text before parsing it
   exactly, then count the places. Nothing is lost, because the value is exact. `1.00001` is
   still rejected. Add a test for both in step 1.

3. **Default log level when `RUST_LOG` is unset.**
   **Decision:** `warn`. Bad rows show up by default, and rejected transactions (`info`) appear
   only on request. This doesn't affect scoring, because logs go to stderr.

4. **Case of the `type` column.**
   **Decision:** match it case-insensitively. `deposit`, `Deposit` and `DEPOSIT` are all
   accepted. Any other word is a bad row and is logged.

These four are not in the README yet. Step 11 adds decisions 1, 2 and 4 to its Assumptions
section, and decision 3 to Usage.

## Deferred (from BR, not in this plan)

These are listed in the README as possible extensions and stay unbuilt:

- the `async` feature and `run_async`;
- a disk-backed `TxStore`;
- a bitmap for disputed IDs, and Roaring for duplicate detection;
- `proptest` comparing both modes on random input, and the multi-threaded embedding test.
