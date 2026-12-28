# Loveletter design

Loveletter is a small language for building AI agents. Coding agents write most
of the code and people review it, so when their needs conflict, human
readability wins.

## Principles for building agents

1. **File based.** Everything that makes up an agent is a plain file: its
   program, labels, settings and run logs. Nothing lives only in a database or
   a dashboard, so people and coding agents can read, search, compare and
   version all of it with the tools they already have.
2. **Readable to people, efficient for agents.** A person can read a program
   and know what it does. A coding agent can find the part it needs and
   understand it from little text, because each thing is written one way, in a
   predictable place, and errors are short but complete.
3. **Runs anywhere.** The same agent runs in a terminal, on a persistent server
   or in a serverless function, without changes.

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
- **Logs are taken at face value.** Someone who can edit a waiting run's log can
  change what it believes happened, including approvals.
- **Text typed in when starting a program is trusted**, even if it was pasted
  from somewhere else.

## Terms

| Term | Meaning |
|---|---|
| **Untrusted** | Data from a tool labeled `untrusted`, or anything based on it, including model output |
| **Risky** | A tool that does something you'd want to control, such as sending email |
| **Safe** | A tool that is neither |
| **Approval** | A person sees the real tool and its exact values, then says yes or no |

## An agent's folder

```
outreach/
  outreach.letter     the program. It runs the agent named after the file
  research.md         a long prompt
  tools.letter        the safety labels
  runs/               a log of each run, kept out of git
```

Model settings will go in `settings.letter` once real models work.

## Rules

**Tools**
- Tools are MCP servers, labeled by a person in `tools.letter`.
- A tool with no label counts as both untrusted and risky.
- Every input has a name, as in `email.send(to: address)`, so values can't be
  swapped by mistake.
- If `tools.letter` changes, `letter run` asks a person to confirm it. Confirmed
  copies are kept in `~/.loveletter`.
- Nothing in a program can mark data as trusted.

**`ask`**
- It can't use risky tools, so every risky action is its own line of code.
- It needs `max_steps` whenever it has tools.
- It returns `Text` unless `->` names another type.
- A long prompt can be its own file: `ask file "research.md"`. The file has to
  be inside the agent's folder, and its `{values}` follow the same rules.

**Approval**
- It's written on the action: `email.send(to: address) with approval`.
- The person sees the real tool and values, with hidden characters spelled out.
- "No" stops the program. If nobody is there, the run waits, and nothing risky
  happens until a person answers.

**Language**
- Types are `Text`, `Number`, `Bool`, `List[...]` and records. They're written
  on an agent's inputs and output, and worked out everywhere else.
- Control flow is `if`, `for` over a list, and agents calling other agents.
- Agents can't call themselves, directly or through others, so no program can
  loop forever.
- Each agent has its own `allow` line. Calling an agent doesn't share tools.

**Failure**
- Any failure stops the program with an error that points to the line.

**Runs**
- Each run writes a log of everything it needed from outside: model answers,
  tool results and approvals.
- Everything else a program does is the same every time. To continue a run, the
  program starts over and takes its earlier answers from the log. No process
  has to stay alive while a run waits.
- A request is logged before it's made. If a crash leaves it unclear whether a
  risky tool finished, the run stops instead of doing it twice.
- Only one process can work on a run at a time.

## Build order

1. `letter check`
2. `letter run` with a fake model and fake tools
3. Claude and real MCP tools
4. `letter serve`, for persistent servers and serverless functions
5. A guide for coding agents, then the four tests below

## Version 1 is done when

1. `examples/outreach` runs end to end with Claude and real tools.
2. It's refused if `with approval` is removed.
3. A coding agent given only the guide writes a working new program within two
   tries.
4. Someone new to Loveletter can read a program and say what it's able to do.

## Open questions

- **Logs on serverless.** The disk there is usually temporary, so logs need
  somewhere lasting to live.
- **Approvals on a server.** A person needs a way to answer without a terminal,
  and we need to know who answered.
- **Labels on a server.** A person has to confirm them before deployment.
- **Agent inputs.** Tool inputs have names, but agent inputs go by position.
- **Making records.** Only `ask` can create one for now.

## After version 1

Private data tracking, notes that last between runs, batch approvals, error
recovery, replaying runs, other model providers, editor support and a package
manager.
