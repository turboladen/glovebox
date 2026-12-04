# ADR-0035: The server serves its workflow guides

- **Status:** Accepted
- **Date:** 2026-12-04

## Context

Claude Desktop is the main interface (ADR-0006), and its project instructions tell Claude how to
do each kind of work: file an invoice, capture a shop's advisory, plan a job, answer "what's
coming", build out the schedule, fix a mistake, look a record up and keep the shop directory.
Written out in full with Claude's role and the steps that open a conversation, those workflows
come to 40,065 characters. Claude Desktop limits a project's instructions to 16,000 characters, so
the owner cannot paste them.

A tool description states what one tool asks and refuses. A workflow says what a description
cannot: the order of calls across tools, what to ask the owner, and how to read one reply before
making the next call.

## Decision

**The server holds one guide per kind of work.** `glovebox-mcp/guides/<topic>.md` is a markdown
text that opens with a `# ` heading, and there are eight: `filing_an_invoice`,
`capturing_an_advisory`, `planning_a_job`, `whats_coming`, `building_the_schedule`,
`fixing_mistakes`, `looking_things_up` and `shops`. `guide::GuideTopic` lists them and compiles
each text into the binary. The guides name tools and reply keys, so they belong to `glovebox-mcp`
and not to `glovebox-shared`.

**The `guide` tool returns a topic's text.** It takes one required argument, `topic`, whose schema
lists the eight values, and answers with the markdown as plain text. It reads no record. Its
description says when each topic applies and tells the client to read a topic before the first
task of that kind in a conversation.

**The project prompt holds what every conversation needs**: Claude's role, the steps that open a
conversation, the list of topics with when each applies, and the ground rules. It tells Claude to
call `guide` before the first task of each kind and says that a guide's text binds like the
instructions do. It stays within 8,000 characters, half of Desktop's limit, so a later rule has
room, and a test fails when it grows past that or leaves a topic out.

**The tool a kind of work starts with names its guide.** The descriptions of `record_service`,
`log_incident`, `plan_appointment`, `plan_work`, `whats_coming`, `add_schedule_item`,
`correct_service` and `delete_service` each say which topic to read first, and
the server's instructions say to call `guide` before the first task of a kind.

**A workflow rule lives in its guide.** A change to what a tool asks or refuses updates the tool's
description, the field docs and the guide topic that restates the rule. The project prompt changes
only for a rule of the opening steps.

## Alternatives considered

- **Trimming the prompt to the limit and relying on the tool descriptions.** The workflows fit
  only by dropping rules, and every later rule then competes with the others for the same 16,000
  characters.
- **Adding the document to the project as a file.** Desktop decides how much of a project file a
  conversation reads, and nothing shows whether every conversation reads all of it.
- **An MCP resource or an MCP prompt.** The protocol leaves a resource to the application and a
  prompt to the person: the application chooses which resources reach the model, and a person
  picks a prompt from a menu. Only a tool is called by the model itself, at the moment the work
  starts.

## Consequences

- A conversation makes one extra tool call for each kind of work it does, and holds that guide's
  text from then on. A conversation that only files invoices never reads the other seven.
- Nothing forces the read. A client may call `record_service` without its guide, and the call
  then follows only what the tool descriptions say. The cues in those tool descriptions, the
  server's instructions and the prompt make that less likely.
- A guide is part of the binary, so it describes the tools that binary offers. `just install` and
  a restart of Claude Desktop update the guidance, and the pasted prompt changes only when the
  role, the opening steps, the ground rules or the list of topics changes.
- A new kind of work is a new file under `glovebox-mcp/guides/`, a new `GuideTopic` value, and a
  line in the `guide` description and in the prompt's list. The tests fail when the files, the
  topic values, the description and the prompt's list disagree.
