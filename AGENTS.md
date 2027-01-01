# vela-lang

## Communication

Chat replies use Chinese (简体中文).

## Ponytail

All coding tasks load the `ponytail` skill.

## TDD

All coding tasks follow TDD.

## Conventions

@docs/conventions.md

## Agent skills

### Issue tracker

GitHub issues in this repo, driven by the `gh` CLI. See `docs/agents/issue-tracker.md`.

### Triage labels

Uses the five default labels: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `GLOSSARY.md` and `docs/adr/` at the repo root. See `docs/agents/domain.md`.

## Vela 工程目标

开始工作、切换任务和每个大功能合并前重读 [核心诉求与验收](docs/requirements.md)，同步更新相关证据和仍未满足的目标。按 [测试约定](docs/testing.md) 进行 TDD。每个大功能按 improve-codebase-architecture 复查、处理问题并记录结果。
