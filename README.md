# Toy payments engine

Reads a CSV of transactions, applies them to client accounts (deposits, withdrawals,
disputes, resolves and chargebacks), and prints the final state of every account as CSV.

## Usage

```sh
cargo run -- transactions.csv > accounts.csv
```

- The input file is the first argument.
- The account CSV goes to stdout. It always starts with the header line, even when the input
  has no transactions.
- An optional `--mode` flag picks how the file is processed:
  - `--mode basic` (default): reads the file once and keeps every deposit in memory.
  - `--mode two-pass`: reads the file twice and keeps only deposits that are disputed
    later. Use it for very large files. See [Efficiency](#efficiency).

  ```sh
  cargo run -- transactions.csv --mode two-pass > accounts.csv
  ```

- Logs go to stderr as plain text without colours, so they never mix with the result.
  Set the level with `RUST_LOG`, e.g. `RUST_LOG=info`. The default is `warn`: bad rows
  are logged, and rejected transactions (logged at `info`) appear only when asked for.

## Design

The engine knows nothing about CSV, files or sockets. It takes one transaction at a time:

```rust
pub fn process(&mut self, transaction: Transaction) -> Result<(), TxError>
```

Everything around it can be swapped:

```text
TransactionReader ──▶ PaymentProcessingPipeline ──▶ PaymentsEngine ──▶ AccountsWriter
 (CSV file, stream)        (error policy)           (TxStore inside)   (CSV to stdout)
```

- **Readers** turn input into `Transaction`s:
  - `GenericCsvStreamReader` takes any `Read`, such as a file, stdin or a TCP stream. The CLI
    uses it in `basic` mode.
  - `FileOptimizedCsvReader` opens a regular file and reads it twice. The CLI uses it in
    `two-pass` mode.
- **`PaymentProcessingPipeline`** connects a reader, the engine and a writer. It decides
  what happens to bad rows and rejected transactions: they are logged and skipped.
- **`TxStore`** is the trait for storing past deposits so they can be disputed later. The
  only implementation is in memory.

Source layout:

```text
src/
  main.rs      CLI wiring
  pipeline.rs  PaymentProcessingPipeline + reader/writer traits
  errors.rs    reader, writer and pipeline errors
  domain/      types, transactions, accounts, engine, TxStore trait, errors
  input/       CSV row parsing and readers
  output/      CSV writer
  storage/     in-memory TxStore
```

### Types

- **IDs:** `ClientId(u16)` and `TxId(u32)` are newtypes, so the compiler stops a tx ID from
  being passed where a client ID is expected.
- **Amounts:** `Amount` wraps `rust_decimal::Decimal`. Arithmetic is overflow-checked with
  `Decimal`'s `checked_add` and `checked_sub`. The rest of the code
  doesn't depend on the representation. A deposit or withdrawal carries a `TxAmount`, which
  can only be built positive with at most 4 decimal places, so the engine never sees an
  invalid amount, whoever builds the transaction.
- **Transactions:** each CSV row is parsed into a flat `CsvRow`, then converted into a
  `Transaction` enum. Only deposits and withdrawals carry an amount, so a dispute with an
  amount, or a deposit without one, can't be represented.
- **Accounts:** an account stores `available` and `held`. `total` is computed as
  `available + held`, so it can't get out of sync.
- **Errors:** the library defines its errors as enums with `thiserror`, e.g. `TxError` for
  rejected transactions, so a program embedding the crate can match on each case. The CLI
  uses `anyhow` to add context such as which file failed to open, then prints the error and
  exits with a non-zero code.

A stored deposit moves through these states:

```text
 Settled ──dispute──▶ Disputed ──chargeback──▶ ChargedBack (final)
    ▲                    │
    └─────resolve────────┘
```

Any dispute, resolve or chargeback that doesn't fit the current state is ignored.

## Assumptions

- **Only deposits can be disputed.** Disputes on withdrawals are ignored, because the spec's
  dispute rule would reduce the victim's available funds instead of restoring them. See
  [Why disputes on withdrawals are ignored](#why-disputes-on-withdrawals-are-ignored).
- **The dispute's client must own the deposit.** A dispute, resolve or chargeback whose client
  doesn't match the deposit's client is ignored.
- **A resolved deposit can be disputed again.** The spec doesn't forbid it, and it happens in
  real life.
- **A locked account rejects deposits and withdrawals.** Disputes, resolves and chargebacks
  are still processed, because they come from the partner and may still need to finish for
  other deposits.
- **`available` may go negative.** Example: deposit 10, withdraw 10, then dispute the deposit.
  The spec says a dispute moves the amount from available to held, and doesn't make that
  depend on the balance.
- **Bad rows are logged to stderr and skipped**, and processing continues. Bad rows are:
  - rows that can't be parsed;
  - rows with more fields than the header;
  - deposits or withdrawals without an amount;
  - zero or negative amounts;
  - amounts with more than 4 decimal places. These are rejected, not rounded, because
    silently changing an amount is worse for a bank than refusing it.
- **Only deposits and withdrawals create an account**, even when the engine rejects them
  (a bad row never creates one). A
  withdrawal by a new client therefore gives an all-zero row in the output. Disputes,
  resolves and chargebacks never create one: they act only on a deposit of the same client,
  and that deposit already created the account.
- **Trailing zeros don't count as decimal places.** `1.00000` is accepted as `1`, because the
  value is exact. `1.00001` is rejected.
- **The `type` column is lowercase only**, as in the spec's examples. `Deposit` is a bad row
  and is logged, so a mistake is visible rather than silently guessed.
- **An amount on a dispute, resolve or chargeback row is ignored.** The row is processed
  normally, as if the amount column were empty, even when the amount isn't a number.
- **Transaction IDs are unique**, as the spec promises. See
  [Known limitations](#known-limitations) for what happens if they aren't.

## Why disputes on withdrawals are ignored

In the real world, disputing a withdrawal means the client says "I didn't take this money
out". If the bank accepts the claim, the money is given back.

The spec's rules can't express that. The client is the victim of the theft, yet the dispute
itself would make them worse off right away: their available drops by the stolen amount a
second time while the claim is open. And if the claim is approved, the chargeback finalizes
that second loss and locks their account.

Worked example: deposit 100, then withdraw 30 as tx 2, then dispute tx 2. After the dispute
there are two possible endings.

| Step                          | Rule applied            | available | held | total |
|-------------------------------|-------------------------|-----------|------|-------|
| deposit 100                   | available +100          | 100       | 0    | 100   |
| withdraw 30 (tx 2)            | available −30           | 70        | 0    | 70    |
| dispute tx 2                  | available −30, held +30 | 40        | 30   | 70    |
| **ending A:** resolve tx 2    | held −30, available +30 | 70        | 0    | 70    |
| **ending B:** chargeback tx 2 | held −30, total −30     | 40        | 0    | 40    |

A correct reversal of the withdrawal would leave a total of 100. Supporting it would need a
second set of rules that the spec doesn't describe, so withdrawal disputes are ignored.

## Efficiency

The input is read row by row, so it is never loaded into memory whole. Two things stay in
memory:

- **Accounts:** one entry per client, 40 bytes each (measured). With all 65,536 possible
  clients, the `HashMap` takes about 5.4 MB.
- **Past deposits:** a deposit has to be kept in case a later row disputes it. Each entry is
  24 bytes (measured). Withdrawals are never stored, because they can't be disputed.

The deposit store is the part that can grow large. In the worst case all ~4.3 billion
possible tx IDs are deposits, which is about 103 GB of raw data. To keep it small for files,
`--mode two-pass` reads the file twice:

1. The first pass collects only the tx IDs that dispute rows point to.
2. The second pass processes everything, and the store keeps only the deposits in that set.

The engine doesn't know about this. Deciding what to keep is internal to the store. The
result is the same as keeping every deposit.

This needs a regular file, because a stream can't be read twice: `two-pass` on a pipe, FIFO
or `/dev/stdin` fed by a pipe exits with an error. A stream reader uses the same store
without the filter.

The default is `basic`, because it reads the file only once and is the simplest path. The
trade-off is memory: on very large files with few disputes, `two-pass` keeps far fewer
deposits.

### Concurrent streams

If the code ran in a server handling thousands of concurrent TCP streams, each stream would
get its own pipeline, engine and store. Streams are assumed independent, so nothing is shared
and nothing needs a lock.

The memory figures above are per connection. Accounts top out around 5 MB, so the deposit
store is what limits how many streams fit at once.

## Using it as a library

The CLI is a thin wrapper around the library. Another program can run the same pipeline
with any input that implements `Read`, for example CSV received over a socket:

```rust
let reader = GenericCsvStreamReader::new(input);            // any Read
let writer = CsvAccountsWriter::new(File::create(path)?);   // any Write
let engine = PaymentsEngine::new(MemoryStore::default());
PaymentProcessingPipeline::new(reader, writer, engine).run()?;
```

`tests/embedding.rs` runs exactly this, with the input held in memory and the output written
to a temp file.

## Testing

- **Unit tests for the engine** cover every transaction type and the state machine above,
  including the edge cases behind the assumptions:
  - disputes pointing to an unknown tx, a withdrawal or another client's deposit;
  - resolves and chargebacks on deposits that aren't disputed;
  - disputing twice, and disputing again after a resolve;
  - anything after a chargeback;
  - what a locked account still accepts;
  - withdrawals with too little money;
  - `available` going negative.
- **Unit tests for parsing** cover spaces, missing amounts, more than 4 decimal places, zero
  and negative amounts, amounts that would be rounded, unknown types, rows with more fields
  than the header, and an amount on a dispute row.
- **Unit tests for the store** cover the two-pass filter and duplicate IDs.
- **CLI integration tests** run the real binary on the sample files in `tests/data/`. Each
  file runs in both `--mode basic` and `--mode two-pass`, and both outputs must equal
  `<name>.expected.csv`, so the two modes are proven to agree. Other CLI tests check that
  stdout holds only the CSV even when the input has bad rows, and that a missing file gives
  a non-zero exit code, and that a header-only input prints the header line. On Unix, they
  also check that `two-pass` refuses a pipe and reads `/dev/stdin` redirected from a file.
- **Output comparison** ignores row order and decimal formatting (`1.5` equals `1.5000`),
  as the task allows.
- **Embedding test**: see [Using it as a library](#using-it-as-a-library).

The sample files come in a few sizes, all small enough to check by hand.

Run everything with:

```sh
cargo test
```

