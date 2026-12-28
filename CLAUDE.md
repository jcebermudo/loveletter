# Working on Loveletter

Read [DESIGN.md](DESIGN.md) for what the language promises, and the map in
[README.md](README.md) to find code.

## Principles

- **Maintainable.** Prefer simple code over clever code. Add a dependency only
  when it saves far more than it costs.
- **Verifiable.** Every rule has a program in `tests/accepted` or
  `tests/rejected`. When you change a safety rule, break it on purpose and make
  sure a test fails.
- **Easy to navigate.** One job per file, named for that job. Keep the map in
  README.md current.
- **Concise, clear and direct.** Comments say why, or state a rule the code
  relies on. Don't repeat what the code already says.

## Rules

- When unsure whether data is trusted, treat it as untrusted.
- Every error says what's wrong and how to fix it. A fix never suggests
  relabeling a tool without asking a person.
- If the language changes, update DESIGN.md in the same change.

## Before you finish

```
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```
