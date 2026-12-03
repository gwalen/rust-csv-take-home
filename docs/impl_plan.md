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
| 5    | `CsvRow` → `Transaction`                   | `input/csv_row.rs`                              |
| 6    | Ports: reader/writer traits and their errors | `handler.rs` (traits only), `errors.rs`       |
| 7    | CSV readers                                | `input/csv_parse.rs`, `csv_stream_reader.rs`, `csv_file_reader.rs` |
| 8    | CSV writer                                 | `output/csv_writer.rs`                          |
| 9    | `Handler`                                  | `handler.rs`                                    |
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
rust_decimal = { version = "1.43", features = ["serde"] }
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
  lib.rs             // pub mod domain, input, output, storage, handler, errors; re-exports
  main.rs
  handler.rs         // Handler + TransactionReader / AccountsWriter traits
  errors.rs          // ReadError, WriteError, HandlerError
  domain/{mod.rs, types.rs, transaction.rs, account.rs, engine.rs, tx_store.rs, error.rs}
  input/{mod.rs, csv_row.rs, csv_parse.rs, csv_stream_reader.rs, csv_file_reader.rs}
  output/{mod.rs, csv_writer.rs}
  storage/{mod.rs, memory_store.rs}
```

Two files are not listed in BR §7:

- `input/csv_parse.rs` holds the parsing loop that both readers share (BR §7: "Both readers use
  shared CSV parsing code"). Step 7 describes it.
- `errors.rs` holds the errors of the reader and writer ports and of the handler. Step 6
  describes it.

`lib.rs` re-exports the types an embedder needs at the crate root. The README's library example
uses them unqualified: `GenericCsvStreamReader`, `CsvAccountsWriter`, `PaymentsEngine`,
`MemoryStore`, `Handler`.

### domain/types.rs

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(transparent)]
pub struct ClientId(pub u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(transparent)]
pub struct TxId(pub u32);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(transparent)]
pub struct Amount(Decimal);
```

`Amount` is a general signed value, because `available` can go negative (BR §5). Rules that apply
only to amounts in input rows, such as "must be positive", are checked in step 5, not here.

`Amount` exposes only what the rest of the code needs, so the representation can be swapped
later (BR §2):

- `checked_add` and `checked_sub`, both returning `Option<Amount>`;
- `ZERO`, `is_positive()`, `decimal_places()`;
- a `Display` impl that prints at most 4 decimal places: `round_dp(4)` then `normalize()`,
  so `1.5000` prints as `1.5`. Watch for negative zero. `normalize()` must not let `-0` print
  as `-0`; add a test.

There is no `+` or `-` operator on `Amount`, so unchecked arithmetic can't be written by mistake.

`serde(transparent)` makes `Amount` deserialize the way `Decimal` does. With the `serde` feature
that accepts a string, which is what the `csv` crate passes in.

### Tests

- `Display`: `1.5` → `"1.5"`, `1.0000` → `"1"`, `-2.25` → `"-2.25"`, zero → `"0"`.
- `checked_add` returns `None` on overflow (`Decimal::MAX` plus 1).
- `decimal_places()` of `"1.2345"` is 4, of `"1.23456"` is 5.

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
  because the engine keeps an invariant: **`available + held` always fits.**
  - A deposit is the only operation that raises the total, and it checks the new total before
    applying (step 4).
  - Disputes and resolves move money between `available` and `held`, so the total stays the
    same.
  - Withdrawals and chargebacks only lower the total.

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
    keep: Option<HashSet<TxId>>,             // None: keep every deposit
    deposits: HashMap<TxId, StoredDeposit>,  // Some(ids): keep only these
}

impl MemoryStore {
    pub fn only(keep: HashSet<TxId>) -> Self { ... }
}
```

`insert` does three things, in this order:

1. If the ID is already in `deposits`, return `DuplicateTx`.
2. If `keep` is `Some` and doesn't contain the ID, return `Ok` without storing.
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
    pub fn process(&mut self, tx: Transaction) -> Result<(), TxError>;
    pub fn accounts(&self) -> impl Iterator<Item = (&ClientId, &Account)>;
}
```

`process` matches on the enum and calls one private method per transaction type.

**Every method checks everything first and changes state last.** A rejected transaction must
leave both the account and the store unchanged. So each method computes the new balances with
checked arithmetic, returns early on any error, and only then writes.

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
4. Subtract (checked) and write. The withdrawal is not stored.

**Dispute:**

1. `store.get_mut(tx)`. If missing: `UnknownTx`.
2. If the deposit's client differs from the row's client: `ClientMismatch`.
3. If the state is not `Settled`: `InvalidState`.
4. `available −= amount`, `held += amount`, both checked. Then the state becomes `Disputed`.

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
fn run(txs: &[Transaction]) -> PaymentsEngine<MemoryStore>;  // ignores Err results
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
- a deposit that would overflow is rejected and leaves the account unchanged.

For the "ignored" cases, also assert which `TxError` variant `process` returned. That proves the
row was rejected for the intended reason, not by accident.

Commit point: "Add payments engine".

---

## Step 5: CsvRow → Transaction

### input/csv_row.rs

```rust
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TxType { Deposit, Withdrawal, Dispute, Resolve, Chargeback }

#[derive(Deserialize)]
pub struct CsvRow {
    #[serde(rename = "type")]
    pub tx_type: TxType,
    pub client: ClientId,
    pub tx: TxId,
    pub amount: Option<Amount>,
}

impl TryFrom<CsvRow> for Transaction {
    type Error = RowError;
    ...
}
```

A dispute row may have no amount column at all (`dispute,1,1`) or an empty one
(`dispute,1,1,`). Two pieces already handle both, so no extra serde attribute is needed:

- `flexible(true)` on the reader (step 7) lets a row have fewer fields than the header.
- `amount: Option<Amount>` becomes `None` when the field is missing or empty, because serde
  treats a missing `Option` field as `None`.

This was checked against `csv` 1 and `rust_decimal` 1.43. `dispute, 1, 1`, `dispute, 1, 1,` and
`resolve,1,1, ` all parse with `amount: None`. Step 7 keeps a test for it.

`RowError` (thiserror) lists why a row is bad:

- `MissingAmount`: deposit or withdrawal without an amount;
- `NonPositiveAmount`: zero or negative;
- `TooPrecise`: more than 4 decimal places. Rejected, not rounded (BR §10).

For dispute, resolve and chargeback the amount is dropped without error (BR §3).

### Tests (BR §12)

These test `TryFrom` directly with a built `CsvRow`. Whitespace is tested in step 7, because
trimming is the reader's job.

- each of the five types converts to the matching variant;
- a deposit and a withdrawal without an amount → `MissingAmount`;
- `0` and `-1` → `NonPositiveAmount`;
- `1.23456` → `TooPrecise`; `1.2345` is accepted;
- `1.00000` is accepted, because trailing zeros are stripped before counting (decision 2);
  `1.00001` → `TooPrecise`;
- a dispute with an amount converts to a plain `Dispute`.

Commit point: "Add CSV row conversion".

---

## Step 6: ports (reader and writer traits)

Defining the traits before their implementations keeps steps 7 and 8 independent of each other.

### handler.rs (this step adds the traits only)

```rust
pub trait TransactionReader {
    fn transactions(self) -> Result<impl Iterator<Item = Result<Transaction, ReadError>>, ReadError>;
}

pub trait AccountsWriter {
    fn write<'a>(&mut self, accounts: impl Iterator<Item = (&'a ClientId, &'a Account)>)
        -> Result<(), WriteError>;
}
```

Return-position `impl Trait` in a trait works on the current toolchain.

### errors.rs

The errors of the ports and the handler, all with thiserror:

```rust
pub enum ReadError {
    BadRow { line: u64, reason: String },  // the handler logs it and continues
    Io(#[from] std::io::Error),            // the handler stops the run
}

pub enum WriteError { Io(#[from] std::io::Error) }

pub enum HandlerError {
    Read(#[from] ReadError),
    Write(#[from] WriteError),
}
```

BR §10 names these errors but doesn't place them. They get their own file, so `handler.rs` holds
only the traits and the `Handler`.

Two error types stay elsewhere:

- `TxError` stays in `domain/error.rs`, because only the domain produces it.
- `RowError` (step 5) stays in `input/csv_row.rs`, because it never leaves the input module.
  The readers turn it into `ReadError::BadRow`.

`ReadError` deliberately has one fatal variant and one per-row variant. That split is how the
handler knows whether to continue (BR §10).

Commit point: none, this step is small. Fold it into step 7.

---

## Step 7: CSV readers

### input/csv_parse.rs (shared)

One function builds the `csv` reader the same way for both readers:

```rust
pub(crate) fn csv_reader<R: Read>(source: R) -> csv::Reader<R> {
    csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .flexible(true)
        .from_reader(source)
}
```

One iterator struct, `CsvTransactions<R>`, turns that reader into
`Result<Transaction, ReadError>` items:

- It reads into one reused `StringRecord` with `read_record`, so no allocation happens per row.
- It deserializes with `record.deserialize::<CsvRow>(Some(&headers))`, then converts with
  `Transaction::try_from`.
- It gets the line number from `record.position()`, for the `BadRow` log line.
- It maps errors like this:

  | Source                                  | Becomes        |
  |-----------------------------------------|----------------|
  | `csv::ErrorKind::Io`                     | `ReadError::Io` |
  | Any other `csv` error (deserialize, UTF-8) | `ReadError::BadRow` |
  | `RowError`                              | `ReadError::BadRow` |

`csv::Reader` buffers internally, so the source doesn't need a `BufReader`.

### input/csv_stream_reader.rs

```rust
pub struct GenericCsvStreamReader<R: Read> { source: R }
```

Its `transactions` returns `CsvTransactions` over `csv_reader(self.source)`. It reads once and
never seeks.

### input/csv_file_reader.rs

```rust
pub struct FileOptimizedCsvReader { path: PathBuf }

impl FileOptimizedCsvReader {
    pub fn new(path: impl Into<PathBuf>) -> Self;
    pub fn disputed_ids(&self) -> Result<HashSet<TxId>, ReadError>;
}
```

- `disputed_ids` opens the file, runs the same parser, and collects the `tx` of every
  `Dispute`. It skips bad rows silently (BR §6) but returns `Io` errors.
- Resolves and chargebacks don't need collecting. They only act on a deposit that was
  disputed first, and that deposit's ID is already in the set.
- `transactions` opens the file again and behaves like the stream reader. This second pass is
  the one whose bad rows get logged.

### Tests

These use in-memory input (`&[u8]`) for the stream reader, and `tempfile` for the file reader.

- Rows with spaces around every field parse (BR §1: `Trim::All`).
- `dispute,1,1` (no trailing comma) and `dispute,1,1,` both parse.
- An unknown type gives `BadRow`, and the rows after it still come through.
- The `BadRow` line number points at the bad row.
- `disputed_ids` on a file with disputes on tx 3 and tx 7 returns `{3, 7}`, and ignores a bad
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

## Step 9: Handler

### handler.rs

```rust
pub struct Handler<R, W, S> { reader: R, writer: W, engine: PaymentsEngine<S> }

impl<R: TransactionReader, W: AccountsWriter, S: TxStore> Handler<R, W, S> {
    pub fn new(reader: R, writer: W, engine: PaymentsEngine<S>) -> Self;
    pub fn run(self) -> Result<(), HandlerError>;
    fn handle(&mut self, item: Result<Transaction, ReadError>) -> Result<(), HandlerError>;
}
```

`run` gets the iterator, calls `handle` per item, and then writes `engine.accounts()`.

`handle` is the only place with the per-item error policy (BR §7, §10):

| Item                         | Action                                    |
|------------------------------|-------------------------------------------|
| `Ok(tx)`, engine returns `Ok` | nothing                                   |
| `Ok(tx)`, engine returns `TxError` | `tracing::info!`, continue           |
| `Err(ReadError::BadRow)`     | `tracing::warn!` with line and reason, continue |
| `Err(ReadError::Io)`         | return the error, which stops the run     |

Borrowing: `run` takes `self`, so destructure it first
(`let Handler { reader, mut writer, mut engine } = self;`) and pass the engine into the loop.
That way the reader is consumed and the engine stays mutable without fighting the borrow
checker. If that makes `handle` awkward as a method, make it a free function taking
`&mut PaymentsEngine<S>`; the rule "one private place for the policy" is what matters.

### Tests

These use test doubles: a reader built from a `Vec<Result<Transaction, ReadError>>`, and a
writer that records the accounts it received.

- A `BadRow` in the middle is skipped, and the rows after it are applied.
- An `Io` error stops the run, returns `HandlerError::Read`, and nothing is written.
- A rejected transaction doesn't stop the run.

Commit point: "Add handler".

---

## Step 10: CLI

### main.rs

```rust
#[derive(Parser)]
struct Args {
    input: PathBuf,
    #[arg(long, value_enum, default_value_t = Mode::Basic)]
    mode: Mode,
}

#[derive(Clone, Copy, ValueEnum)]
enum Mode { Basic, TwoPass }   // clap spells it `two-pass`
```

`main` returns `anyhow::Result<()>`:

1. Set up `tracing_subscriber::fmt()` with `.with_writer(std::io::stderr)` and an `EnvFilter`
   read from `RUST_LOG`. Default to `warn` when it is unset. See decision 3 at the end.
2. Parse the arguments.
3. Build the writer: `CsvAccountsWriter::new(io::stdout().lock())`.
4. Build the reader and store for the mode, then run the handler:
   - `basic`: `File::open(&input)` with `.with_context(|| format!("cannot open {}", ...))`,
     then `GenericCsvStreamReader` and `MemoryStore::default()`.
   - `two-pass`: `FileOptimizedCsvReader::new(&input)`, then
     `MemoryStore::only(reader.disputed_ids()?)`, again with context.

The two branches have different reader types, so each branch builds and runs its own
`Handler`. Don't box the reader to share code; two short branches are clearer.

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
| `bad_rows`                 | Unknown type, missing amount, 5 decimal places, zero and negative amounts, a garbage line |
| `precision_and_whitespace` | Amounts with 0–4 decimal places, extra spaces, missing trailing amount column |
| `mixed_clients`            | A few clients interleaved out of order, around 30 rows        |

### tests/common/mod.rs

A helper that parses a CSV output into rows sorted by client, with amounts parsed as `Decimal`.
Comparing those rows makes `1.5` equal to `1.5000` and ignores row order (BR §12).

### tests/cli.rs (assert_cmd)

- For every pair in `tests/data/`, run the binary with `--mode basic` and with
  `--mode two-pass`. Both outputs must equal the expected file. Write it as one loop over the
  directory, so a new pair is picked up without new code.
- Run once without `--mode`, to prove `cargo run -- file.csv` (the scorer's form) works.
- On `bad_rows`: stdout parses as a valid accounts CSV, and stderr is not empty.
- A missing file exits non-zero. No arguments exits non-zero. An unknown `--mode` exits
  non-zero.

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

- The source layout block lists `handler.rs` but not `errors.rs`. Add an `errors.rs` line.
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
   **Decision:** accept it. Strip trailing zeros with `normalize()` before counting the places.
   Nothing is lost, because the value is exact. `1.00001` is still rejected. Add a test for both
   in step 5.

3. **Default log level when `RUST_LOG` is unset.**
   **Decision:** `warn`. Bad rows show up by default, and rejected transactions (`info`) appear
   only on request. This doesn't affect scoring, because logs go to stderr.

4. **Case of the `type` column.**
   **Decision:** accept lowercase only, as in the task's examples. `Deposit` becomes a bad row
   and is logged, so a mistake is visible rather than silently guessed.

These four are not in the README yet. Step 11 adds decisions 1, 2 and 4 to its Assumptions
section, and decision 3 to Usage.

## Deferred (from BR, not in this plan)

These are listed in the README as possible extensions and stay unbuilt:

- the `async` feature and `run_async`;
- a disk-backed `TxStore`;
- a bitmap for disputed IDs, and Roaring for duplicate detection;
- `proptest` comparing both modes on random input, and the multi-threaded embedding test.
