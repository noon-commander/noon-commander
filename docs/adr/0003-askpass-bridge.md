# 0003. Authentication prompts through an askpass bridge

- Status: Accepted; amended by [ADR 0169](0169-a-job-takes-the-terminal-before-its-program-runs.md): a second `unsafe` hook of `pre_exec`, in `noc-tools`, gives a job the terminal
- Date: 2026-10-01

## Context

ssh asks for passwords, key passphrases, OTP codes, and host-key confirmations on `/dev/tty`. Inside a full-screen TUI this corrupts the screen and steals input. The `openssh` crate avoids the problem by supporting only password-less authentication, which is not acceptable for Noon Commander.

## Decision

- Every non-interactive ssh process is spawned in a new session (`setsid`), so it has no controlling terminal, with this environment: `SSH_ASKPASS` set to the path of the `noc` binary, `SSH_ASKPASS_REQUIRE=force`, the bridge socket path, and a per-process token.
- When ssh needs input, it runs `noc <prompt>`. Seeing the bridge variables, the binary acts as a small client: it sends the prompt and the `SSH_ASKPASS_PROMPT` hint (`confirm`, `none`, or unset) to the TUI over the Unix socket and prints the answer to stdout.
- The TUI shows a modal dialog: masked input for passwords and codes, yes/no for host keys, and a notice for FIDO touch requests (hint `none`). A notice waits for something done outside, a touch of a key or Touch ID, so its dots turn in front of its title, and its one button is Cancel, which stops connecting: an OK would hide the dialog alone while ssh waited on.
- ssh tells askpass nothing but the text and the hint; whether to echo the answer does not reach it. So a question about a host key is known by its text, which OpenSSH never translates: it starts with `The authenticity of host` and ends with `(yes/no/[fingerprint])?`, starts with `Warning: the` and ends with `(yes/no)?`, or is `Accept updated hostkeys? (yes/no):` or one of the questions ssh asks again after another answer (`HOST_KEY_QUESTIONS` in `askpass.rs`). Both ends count: ssh puts `(user@host)` before any text a server sends through keyboard-interactive authentication, so a server cannot pass its question for one about a host key. Such a question shows in the colors of warnings. Any other text with `(yes/no` is a question of the server: Yes and No, whose No answers `no`. What lies between the ends, such as the fingerprint, is shown as it is, never parsed: its form changes between versions of OpenSSH.
- A refusal from askpass reaches ssh as an empty answer: an empty password or code goes to the server, fails, and is asked for again, up to `NumberOfPasswordPrompts` times. So Cancel or Esc on a password, a code, or a question of the server stops connecting to the host, as Esc in a waiting panel does. The prompt stays unanswered until ssh is gone, so that the empty answer never reaches the server. OK on an empty field is the empty answer, with which ssh skips a key whose passphrase it asked for. A host key declined ends the attempt in ssh itself.
- Answers are held in `secrecy::SecretString` and are never logged or written to disk.
- Protocol: one JSON line from the client (`token`, `context`, `prompt`, `hint`) and one JSON line back (`answer` with the text, or `cancel`). The server accepts connections only from the same uid and only with the right token, compared in constant time. If the client disconnects first, for example because ssh gave up, the UI gets a `Closed` event and drops the dialog.
- The command-line subcommands answer prompts on `/dev/tty` instead of in a dialog.

## Consequences

- All prompt types work, including keyboard-interactive authentication and `ProxyJump` hops, because child ssh processes inherit the environment.
- OpenSSH 8.4 or newer is required (8.7 for other reasons, see [ADR 0001](0001-wrap-system-openssh.md)).
- The askpass client path must start fast and must not initialize the TUI.
- `setsid` needs a small `unsafe` `pre_exec` block, the only planned use of `unsafe`.
