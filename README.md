# Loveletter

A small language for building AI agents. Agents can write it, and people can
read it and know what an agent is able to do.

```
agent outreach(topic: Text, to: Text) -> Text:
    allow web.search, web.read, email.send

    notes = ask file "research.md" -> List[Text]:
        tools: web.search, web.read
        max_steps: 10

    draft = ask "Write a short email about {topic} using {notes}" -> Draft

    email.send(to: to, subject: draft.subject, body: draft.body) with approval
    return "Sent to {to}"
```

Loveletter refuses this program if you remove `with approval`, because the
email is based on web pages and nobody has looked at it:

```
error: untrusted data reaches `email.send` without approval
  --> outreach.letter:15:5
15 |     email.send(to: to, subject: draft.subject, body: draft.body)
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
why: line 10: `web.search` is labeled untrusted
why: line 9: so `notes` is untrusted
why: line 13: so `draft` is untrusted
fix: add `with approval` after the call
```

**Status:** early development. Programs can be checked, and run with Claude and
real tools or with fake ones. Running on a server comes next. See
[DESIGN.md](DESIGN.md) for the rules, the limits and the plan.

## Try it

You need [Rust](https://rustup.rs) and a C compiler (on a Mac, run
`xcode-select --install`). `--fake` uses a made-up model and tools, so it's free
and nothing is really sent:

```
cargo run -- check examples/outreach
cargo run -- run examples/outreach --fake topic=honeybees to=ana@example.com
```

If a run stops to wait for a person, or loses its connection, continue it with
`letter resume` and the log it names.

### With Claude

This costs a little money each time. Sign in once, then run a small example:

```
ant auth login   # or set ANTHROPIC_API_KEY, ant CLI: https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart
cargo run -- run examples/explain topic=rainbows
```

Each agent's `settings.letter` names its model.

### With real tools

Tools come from [MCP servers](https://modelcontextprotocol.io). In
`tools.letter`, give each server the command that starts it, and label its tools:

```
server github = "github-mcp-server stdio --read-only":
    issue_read: untrusted
    list_issues: untrusted
```

Label a tool `untrusted` if it can return text that a stranger wrote, `risky` if
it does something you'd want to control, both, or `safe` if it's neither. A
server gets your environment variables, so set the keys it needs there.

## Find your way around

| Path | What's there |
|---|---|
| `src/main.rs` | The `letter` command |
| `src/project.rs` | Loads an agent's folder |
| `src/syntax/` | Turns text into a tree |
| `src/prompts.rs` | Fills in prompts kept in their own files |
| `src/labels.rs` | Reads the servers and safety labels in `tools.letter` |
| `src/settings.rs` | Reads the model's name in `settings.letter` |
| `src/confirm.rs` | Remembers which labels a person confirmed |
| `src/check/` | Finds problems, with one file per kind |
| `src/check/flow.rs` | Follows untrusted data, the heart of the language |
| `src/run/interpreter.rs` | Runs a program |
| `src/run/ask.rs` | Runs one `ask`, step by step |
| `src/run/log.rs` | Logs a run, and lets it continue later |
| `src/run/outside.rs` | What a program can ask of models, tools and people |
| `src/run/real.rs` | Answers with Claude (`claude.rs`) and MCP servers (`mcp.rs`) |
| `src/run/fake.rs` | Answers with made-up values |
| `src/terminal.rs` | Asks a person questions |
| `src/diagnostic.rs` | How errors are built and shown |
| `examples/` | Agents to read and copy |

## Test it

```
cargo test
```

| Path | What it tests |
|---|---|
| `tests/accepted/` | Programs that must pass |
| `tests/rejected/` | Programs that must fail, with each error marked on its line |
| `tests/noninterference.rs` | The main safety promise, on 30,000 random programs |
| `tests/run.rs` | Results, approvals, crashes and continuing |
| `tests/claude.rs` | What is sent to Claude, and how its replies are read |
| `tests/real.rs` | Whole runs, with a stand-in for Claude and a small MCP server |
| `tests/command.rs` | The `letter` command |

The tests never use the network or your Claude account.

To test a rule, add a program to `tests/accepted` or `tests/rejected`. In a
rejected program, end each line that should fail with `# error: ` and part of
the message.

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you prefer.
