---
name: fork-issue
description: >
  Turn a drydevelopment/rainfrog GitHub issue into a docs/plans/ design doc.
  Use when the user runs /fork-issue, asks to plan a rainfrog GitHub issue
  or epic, or says write the plan for issue #N on this fork.
argument-hint: "<issue-number>"
---

# Plan a rainfrog fork issue

Required argument: issue number or URL (example `/fork-issue 13`). If missing, ask. Always `--repo drydevelopment/rainfrog`.

Match plan shape to `docs/plans/result-set-tabs.md` and `docs/plans/grok-agents.md` (header table, locked Decisions, Overview, Background, Goals/Non-goals, Design, PR slices, Testing Plan, Quality bar, Assumptions, changelog notes). Product decisions: `docs/plans/grok-agents.md` and `AGENTS.md`. Do not copy those files into the new plan except the header field list.

## Steps

1. `gh issue view N --repo drydevelopment/rainfrog --json title,body,labels,state,comments,url`
2. Ground in this crate: search real files before locking keys, capture points, or UX. Read `AGENTS.md`. When DataGrip, Neovim, and upstream disagree, DataGrip-in-the-TUI wins (run model, results, explorer, connections).
3. Ask only leftover ambiguities. Do not re-ask locked sacred keys or Title Case chrome.
4. Spawn `issue-slicer` (`.grok/agents/issue-slicer.md`) to draft `docs/plans/<slug>.md`. If spawn is unavailable, write it in this session. If that path already exists, ask before overwriting.
5. Comment on the issue with the plan path. Set Project 1 Plan path:

```sh
gh project item-edit 1 --owner drydevelopment --url https://github.com/drydevelopment/rainfrog/issues/N --field "Plan path" --text "docs/plans/<slug>.md"
```

6. List PR-sized slices inside the plan. Do not `gh issue create`, commit, push, or implement unless asked.
7. Offer `/fork-pr` once they want the first slice.

For architecture questions, follow `feature-dev` / `design-doc-writer` patterns; the artifact is still `docs/plans/<slug>.md`.
