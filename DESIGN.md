# Loveletter design

Loveletter is a small language for building AI agents. Coding agents write most
of the code and people review it, so when their needs conflict, human
readability wins.

## The promise

1. An agent can only use the tools on its `allow` line.
2. Untrusted data can't reach a risky tool, or decide whether it runs, without
   a person's approval.

Both are checked before a program runs, and again while it runs.

## What it doesn't promise

- **A model can still be fooled.** Loveletter limits the damage it can do.
- **Private data can leak** through a tool that isn't risky, such as in a web
  address the model opens.
- **Labels are taken at face value.** A wrong label in `tools.letter` breaks the
  promise. This includes a tool that stores untrusted data and returns it later
  without an `untrusted` label.
- **Untrusted data can stop a program** by causing a failure.
- **Text typed in when starting a program is trusted**, even if it was pasted
  from somewhere else.

## Terms

| Term | Meaning |
|---|---|
| **Untrusted** | Data from a tool labeled `untrusted`, or anything based on it, including model output |
| **Risky** | A tool that does something you'd want to control, such as sending email |
| **Safe** | A tool that is neither |
| **Approval** | A person sees the real tool and its exact values, then says yes or no |

## Rules

**Tools**
- Tools are MCP servers, labeled by a person in `tools.letter`.
- A tool with no label counts as both untrusted and risky.
- If `tools.letter` changes, `letter run` asks a person to confirm it.
- Nothing in a program can mark data as trusted.

**`ask`**
- It can't use risky tools, so every risky action is its own line of code.
- It needs `max_steps` whenever it has tools.
- It returns `Text` unless `->` names another type.

**Approval**
- It's written on the action: `email.send(to, body) with approval`.
- "No" stops the program. So does having nobody there to answer.

**Language**
- Types are `Text`, `Number`, `Bool`, `List[...]` and records. They're written
  on an agent's inputs and output, and worked out everywhere else.
- Control flow is `if`, `for` over a list, and agents calling other agents.
- Agents can't call themselves, directly or through others, so no program can
  loop forever.
- Each agent has its own `allow` line. Calling an agent doesn't share tools.

**Failure**
- Any failure stops the program with an error that points to the line.
- Every run keeps a log on this machine.

## Build order

1. `letter check`
2. `letter run` with a fake model and fake tools
3. Claude and real MCP tools
4. A guide for coding agents, then the four tests below

## Version 1 is done when

1. `examples/outreach` runs end to end with Claude and real tools.
2. It's refused if `with approval` is removed.
3. A coding agent given only the guide writes a working new program within two
   tries.
4. Someone new to Loveletter can read a program and say what it's able to do.

## Open questions

- **Tool arguments.** MCP tools take named arguments, but calls list them by
  position. We need a way to match them up before step 3.
- **Long prompts.** Text has to fit on one line for now.
- **Making records.** Only `ask` can create one for now.

## After version 1

Private data tracking, batch approvals, error recovery, replaying runs, other
model providers, editor support and a package manager.
