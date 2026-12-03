<!-- markdownlint-disable MD041 -->
<!--
Any HTML comment will be stripped when the markdown is rendered, so you don't need to delete them.
-->

## Summary

<!-- Short description of what this PR does. -->

## Pull request checklist

- [ ] I am targeting the branch `CONTRIBUTING.md` names (`rust-rewrite` until `1.0.0`)
- [ ] I have **rebased** this branch on top of the destination branch
- [ ] I have executed `make check` locally *before creating the commit* and it has run successfully
- [ ] Each commit type matches whether the change ships: `fix`/`feat` for anything users should
  receive in the application, a non-release type otherwise (see `AGENTS.md`, Commit messages)
- [ ] Every new user-visible string is translatable
- [ ] I have performed a self-review of my own code
- [ ] There are no `WIP` commits in this PR

## Type of changes

<!-- Tick all that apply: -->

- [ ] 🐛 Bug fix
- [ ] ✨ New feature
- [ ] 🔧 Refactoring
- [ ] 📜 Docs
- [ ] 🧰 CI / tooling / infra
- [ ] Other (describe in Summary)
