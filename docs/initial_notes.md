1) we need to use streaming while reading the file to optimize the memory usage and avoid loading the whole file into memory at once

2) We can use rust_decimal or an i64 scaled by 10^4 (4 decimal places) to handle the amounts. Discuss the pros and cons of each approach. 
rust_decimal is a standard in final calculations.

3) We we will need strong types for each transaction type (deposit, withdraw, dispute, resolve, chargeback) and enum with transaction states cos of dispute possibility. Draft structs, transaction type and state machine.

4) We need to discuss what kind of transaction can be disputed, for me it seems that only deposits but we need to verify this.

5) user ID is u16 so there might be max 65 535 user entries to hold in memory per csv (we need to store it in memory before we can send to to the file
as we do not know when last tx for given user is in the csv).
Given the output layout: client, available, held, total, locked
We need to use HashMap to store data for each user, where key is the user id. One observant is that we might not need to store total and just calculate it on the fly as it is a sum of available and held. Verify this assumption.
Give estimate of memory usage for this struct.

6) We need to asses (memory footprint) or take into account logic that for a transaction to be disputed later we need to store for the time of whole stream processing as we do not know when the transaction will be disputed (if at all, but there is such possibility). 
TxId is of type u32 which possibly gives us 4 294 967 295 transactions to store in memory (which is a lot).
I have an idea that in case of file processing we could make an optimization which would read the file twice: first to check which and and how many transactions
are disputed and then second time to process data. That would allow us to reduce the amount of memory used for storing transactions to be disputed.
Also we should abstract Storage interface to make it extensible as for very large datasets we might need to use external storage as data base or KV store cache,
for simplicity here I think we should use memory storage with HashMap as base storage solution.

7) Considering this question from the task:  "What if your code was bundled in a server, and these CSVs came from thousands of concurrent TCP streams?" we should assume that we might have different kind of inputs (possible also outputs) and for that we need an architecture that would handle this like hexagonal architecture or similar kind of modularity. This sentence it self implies that we might have tcp streams (as extension) or disk files as base requirement.   

8) This mention : "What if your code was bundled" also implies that we should take into account that this solution should be flexible to enough
so that we can embed in a bigger server application, so we need lib.rs with main logic and main.rs would be a cli entry point.



 I want pluggable infrastructure input_reader -> Handler that has reader and writer and passes tx to engine -> output_writer (also potentially pluggable)