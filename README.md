# Loveletter

A small language for building AI agents. Agents can write it, and people can
read it and know what an agent is able to do.

```
agent outreach(topic: Text, to: Text) -> Text:
    allow web.search, web.read, email.send

    notes = ask "Find three recent facts about {topic}" -> List[Text]:
        tools: web.search, web.read
        max_steps: 10

    draft = ask "Write a short email about {topic} using {notes}" -> Draft

    email.send(to, draft.subject, draft.body) with approval
    return "Sent to {to}"
```

`letter check` refuses this program if you remove `with approval`, because the
email is based on web pages and nobody has looked at it:

```
error: untrusted data reaches `email.send` without approval
  --> outreach.letter:15:5
15 |     email.send(to, draft.subject, draft.body)
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
why: line 10: `web.search` is labeled untrusted
why: line 9: so `notes` is untrusted
why: line 13: so `draft` is untrusted
fix: add `with approval` after the call
```

**Status:** `letter check` works. Running programs comes next. See
[DESIGN.md](DESIGN.md) for the rules, the limits and the plan.

## Try it

You need [Rust](https://rustup.rs).

```
cargo run -- check examples/outreach/outreach.letter
```

## Find your way around

| Path | What's there |
|---|---|
| `src/main.rs` | The `letter` command |
| `src/lib.rs` | The steps from a file to its problems |
| `src/syntax/` | Turns text into a tree |
| `src/labels.rs` | Reads the safety labels in `tools.letter` |
| `src/check/` | Finds problems, with one file per kind |
| `src/check/flow.rs` | Follows untrusted data, the heart of the language |
| `src/diagnostic.rs` | How errors are built and shown |
| `examples/` | Programs to read and copy |
| `tests/accepted/` | Programs that must pass |
| `tests/rejected/` | Programs that must fail, with each error marked on its line |

## Test it

```
cargo test
```

To test a rule, add a program to `tests/accepted` or `tests/rejected`. In a
rejected program, end each line that should fail with `# error: ` and part of
the message.
