# Working on coded

Every change that alters what someone sees or does in coded also updates its docs, in the same commit:

1. Update `README.md`: keys, session names, marks, how it works, and the file table.
2. Run `UPDATE_SCREENSHOTS=1 cargo test screenshots`, then look at the SVGs in `docs/screenshots`.
3. For something new worth seeing, add a screenshot to `src/screenshots.rs` and the README.
4. Run `cargo test`. It fails if a screenshot is out of date.

This repository is personal. Never add names, tickets, code or documents from work projects, including
in tests and screenshots. Use the made-up Paperback bookshop project instead.
