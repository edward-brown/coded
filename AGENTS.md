# Working on coded

Every change that alters what someone sees or does in coded also updates its docs, in the same commit:

1. Add it to `CHANGELOG.md` in a new version at the top, and put the same version in `Cargo.toml`. Use
   the middle number for something new and the last one for fixes. If the top version hasn't been
   committed yet, add to that one instead. Write what someone using coded will notice, not how it works.
2. Update `README.md`: keys, session names, marks, how it works, and the file table.
3. Run `UPDATE_SCREENSHOTS=1 cargo test screenshots`, then look at the SVGs in `docs/screenshots`.
4. For something new worth seeing, add a screenshot to `src/screenshots.rs` and the README.
5. Run `cargo test`. It fails if a screenshot is out of date, or the changelog and version disagree.

This repository is personal. Never add names, tickets, code or documents from work projects, including
in tests and screenshots. Use the made-up Paperback bookshop project instead.
