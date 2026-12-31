# Help with Power Explorer

Thank you for looking in. All of these help:

- **A mistake, or an idea:** [open an issue](https://github.com/mhabedini/power-explorer/issues). Say what you did, what happened and what you expected, with the
  version of Power Explorer (Settings, About) and of Windows. A picture helps, but look first whether it shows something private.
- **A translation that reads wrong:** each language is one file in `src/langs/` (Farsi is `src/fa.rs`), with the English text on the left and
  the translation on the right. Only the right side changes.
- **Code:** [docs/building.md](../docs/building.md) tells how to build and test it, and `docs/design/` why things are as they are. For anything larger, open an issue first,
  so that no work is lost.

Before you send a change:

1. `cargo test --profile quick` passes.
2. A new text in the window has a translation in every language; a test names those that are missing.
3. A new library has a licence that fits the GPL 3, and `third-party-licences.txt` is made again, as docs/building.md says.

What you send is given under the licence of the program, the [GNU General Public License, version 3](../LICENSE).
