# Toy payments engine

Reads a CSV of transactions, applies them to client accounts (deposits, withdrawals,
disputes, resolves and chargebacks), and prints the final state of every account as CSV.

## Usage

```sh
cargo run -- transactions.csv > accounts.csv
```

## Design

The engine knows nothing about CSV, files or sockets. It takes one transaction at a time:

```rust
pub fn process(&mut self, transaction: Transaction) -> Result<(), TxError>
```

Everything around it can be swapped:

```text
TransactionReader ──▶ PaymentProcessingPipeline ──▶   AccountsWriter
 (CSV file, stream)        (error policy)          (CSV to defined output)
                               |
                          PaymentsEngine
                          (TxStore inside)
```

- **Readers** turn input into `Transaction`s:
  - `GenericCsvStreamReader` takes any `Read`, such as a file, stdin or a TCP stream. The CLI
    uses it in `basic` mode.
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
- **Transaction IDs are unique**, as the spec promises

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

- **Unit tests** cover the engine (every transaction type and the dispute edge cases), CSV
  parsing, the pipeline, the deposit store and the output writer.
- **Integration tests** in `tests/`:
  - `cli.rs` runs the binary on the sample files in `tests/data/` in both modes and compares
    the output with `<name>.expected.csv`, ignoring row order and decimal formatting;
  - `embedding.rs` runs the pipeline as a library; see
    [Using it as a library](#using-it-as-a-library).

The sample files come in a few sizes, all small enough to check by hand.

Run everything with:

```sh
cargo test
```

