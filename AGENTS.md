# Working on coded

Every change that alters what someone sees or does in coded also updates its docs, in the same commit:

1. Add it to `CHANGELOG.md` in a new version at the top, and put the same version in `Cargo.toml`. Use
   the middle number for something new and the last one for fixes. If the top version hasn't been
   committed yet, add to that one instead. Write what someone using coded will notice, not how it works.
2. Update the page in `docs` that covers it: `guide.md` for keys, marks and everything in general,
   `tickets.md`, `azure-devops.md`, `aws.md`, `settings.md`, or `how-it-works.md` for what it reads and writes and the file table.
   `README.md` is the front page. Keep it short, and only change it for something a newcomer should know.
3. Run `UPDATE_SCREENSHOTS=1 cargo test screenshots`, then look at the SVGs in `docs/screenshots`.
4. For something new worth seeing, add a screenshot to `src/screenshots.rs` and the page that covers it.
   `screenshots_tour` makes the moving picture at the top of the README from some of the others.
5. If people could reasonably want it another way, make it a setting in `src/settings.rs` rather than fixing it in the
   code, with a preview in `src/ui/settings.rs`.
6. Run `cargo test`. It fails if a screenshot is out of date, a link in the docs goes nowhere, or the changelog and
   version disagree.

This repository is personal. Never add names, tickets, code or documents from work projects, including
in tests and screenshots. Use the made-up Paperback bookshop project instead.
