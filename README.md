# xteams

An unofficial Microsoft Teams command-line client that talks to Teams using the
**credentials already stored by the New Teams desktop app** — no Microsoft Graph
API, no Azure/Entra app registration, no admin approval required.

> [!WARNING]
> `xteams` uses Teams' private, undocumented HTTP
> APIs. It works only with *your own* account and it only has the permissions you
> have. It is not (entirely) based on the offical Graph API documented by Microsoft
> and may break at any time, without prior warning. Use at your own risk.

## Why

The official Graph API requires an approved Azure app, which many organizations lock
down. `xteams` sidesteps that by reusing the tokens the Teams desktop app already
holds — the same way the app itself talks to the backend.

## Status

| Area | Status |
|------|--------|
| Auth / credential extraction (macOS) | ✅ working |
| Chats, messages, threads, posting, editing, reactions | ✅ working |
| Channel list / search (channels you follow) | ✅ working |
| Team list / search, user search, calendar events (via `auth login`) | ✅ working |
| Calendar: create recurring events, multiple calendars | ⏳ not supported |
| Seed the m365 CLI (`auth seed m365`) with a Graph token | ✅ working |
| Team join | ⏳ deferred (write op; endpoint unverified) |
| `auth login` + all commands, on macOS / Windows / Linux | ✅ cross-platform (device-code; no Teams app) |
| Windows cookie fallback (no login) | 🧪 implemented, **untested** |

## Requirements

- **`xteams auth login` (device-code) works on macOS, Windows, and Linux** — it
  needs only a browser to complete sign-in, no Teams app.
- **Cookie fallback (no login)** reads the local **New Teams** ("Teams 2.0")
  install:
  - **macOS** — fully supported (bundle `com.microsoft.teams2`), signed in.
  - **Windows** — implemented but **untested** (`MSTeams_8wekyb3d8bbwe`); may
    require Teams closed, and does not cover App-Bound-Encryption (`v20`)
    cookies.
  - **Other platforms** — not supported; use `xteams auth login`.
- **Rust** (2024-edition toolchain) to build.

## Install

Future `v*` tags publish platform archives to [GitHub Releases](https://github.com/boazy/xteams-cli/releases)
with a `checksums.txt` manifest. macOS and Linux use `tar.gz`;
Windows uses `zip`.

### Install with mise

If `mise` is not installed, follow the [official mise installation instructions](https://mise.jdx.dev/getting-started.html).
Then install the latest GitHub Release globally:

```sh
mise use -g github:boazy/xteams-cli
```

`-g` records `xteams` in mise's global configuration, making it available from
any directory.

### Build from source

```sh
git clone <this repo>
cd xteams-cli
cargo build --release
# binary at ./target/release/xteams
```

## Usage

`xteams` uses a two-tier `<category> <verb/subcommand>` layout. Add `-j` /
`--json` to any command for machine-readable output.

```
xteams auth status                                      # who am I? token status
xteams auth login                                       # device-code sign-in (unlocks team/user/calendar)
xteams auth logout                                      # forget the device-code sign-in
xteams auth seed m365                                   # let the m365 CLI use your Graph token (see below)
xteams chat list [-n N]                                 # recent 1:1 / group chats
xteams channel list [team]                              # channels you follow (optional name filter)
xteams channel search <query>                           # find channels by name
xteams message list <conversation> [-n N] [-O FMT]      # last N messages
xteams message read <conversation> [id] [-O FMT]        # a single message
xteams message new  <conversation> [--content TEXT] [-I FMT] [--reply-to <id>]
xteams message edit <conversation> [id] [--content TEXT] [-I FMT]
xteams message react <conversation> [id] <emoji>        # e.g. like, heart, laugh
xteams thread list <conversation> [-n N] [-a] [-O FMT]  # threads (top-level msg each; -a adds replies)
xteams thread read <conversation> [root-id] [-O FMT]    # one thread: root + replies, chronological
xteams team list                                        # teams you belong to (needs `xteams auth login`)
xteams team search <query>                              # find teams by name
xteams user search <query>                              # find people by name / email
xteams calendar list --from WHEN [-d DAYS] [-r]         # events from WHEN on (-d default 7; -r: days back, newest first)
xteams calendar list --range START..END [-r]            # events in a range (date-only END includes that day)
xteams calendar upcoming [-d DAYS] [-r]                 # same as `calendar list --from now`
xteams calendar get <id> [--series] [-O FMT]            # one event: attendees, join link, description
xteams calendar new --subject S --start WHEN [--end WHEN | --duration 45m] [--all-day]
                    [--location L] [--attendee WHO]... [--optional WHO]... [--online]
                    [--show-as busy|free|...] [--content TEXT|-] [-I FMT]
xteams calendar edit <id> [--series] [same options] [--add-attendee WHO]...
                    [--add-optional WHO]... [--remove-attendee WHO]... [--timed]
xteams calendar delete <id> [--series] [--comment TEXT] # --comment: cancel with a message
xteams calendar rsvp <id> accept|tentative|decline [--series] [--comment TEXT] [--no-send]
```

`<conversation>` is a Teams conversation id — a channel (`19:...@thread.tacv2`)
or a chat (`19:...@unq.gbl.spaces`) — or a **Teams link** you copied from the
app (see below). Discover ids with `chat list` / `channel list`.

### Pasting Teams links

Anywhere a `<conversation>` is accepted you can paste a link the Teams app
generates (`https://teams.microsoft.com/l/…`,
`https://teams.cloud.microsoft/l/…`, or `msteams:/l/…`) — for a channel, chat,
team, or a specific message. The conversation id is taken from the link. When
the link points at a **message**, the message id is used too, so you can drop
the separate `[id]` argument: `message read`/`edit`/`react` target that message,
while `thread read` and `message new --reply-to` target its thread (preferring
  the link's `parentMessageId`). An explicitly typed id still wins. Quote the
  URL so your shell doesn't split it on `&`.

### Message content & formats

`message new`/`edit` take the body from `--content`, or from **stdin** when
`--content` is omitted. The body is converted to the HTML Teams stores on the
wire; `-I/--content-input-format` picks how it is interpreted (default
`markdown`):

- `markdown` — CommonMark (+ tables, strikethrough, task lists)
- `plain` — literal text (HTML-escaped, newlines become `<br>`)
- `html` — raw RichText/Html, sent verbatim
- `pandoc:<fmt>` — delegate to [pandoc](https://pandoc.org): `pandoc --from
  <fmt> --to html`

These three post the same **bold** message:

```sh
xteams message new 19:abc@thread.tacv2 --content "**Bold Text**" # markdown (default)
xteams message new 19:abc@thread.tacv2 --content "<p><b>Bold Text</b></p>" -I html
echo "**Bold Text**" | xteams message new 19:abc@thread.tacv2 # stdin
```

### Mentions

Write `@{…}` tokens anywhere in the body (any input format) to @-mention
people or channels — xteams generates both the mention HTML and the
`properties.mentions` metadata Teams needs for the mention to highlight and
notify:

- `@{name or email}` — a person, resolved via people search (requires `xteams
  auth login`). If several people match, the unique exact display-name/email
  match wins; otherwise xteams errors listing the candidates and their MRIs.
- `@{#channel name}` — a channel, matched against the channels you follow
  (same source as `channel list`; no `auth login` needed). The name must match
  a channel topic exactly (case-insensitive) and uniquely; near-misses are
  listed as candidates with their ids.
- `@{<mri>|<Display Name>}` — explicit MRI, no lookup needed; works without
  `auth login`. Person MRIs look like `8:orgid:<aad-object-id>` (from `xteams
  user search`), channel MRIs are the channel's id, `19:…@thread.tacv2` (from
  `xteams channel list`).
- `@@{` escapes a literal `@{`; tokens inside code spans/blocks stay literal.

```sh
xteams message new 19:abc@thread.tacv2 --content 'ping @{Ada Lovelace}, PTAL'
xteams message new 19:abc@thread.tacv2 --content 'moved to @{#Proto Mapping}'
xteams message new 19:abc@thread.tacv2 --content 'ping @{8:orgid:11111111-2222-3333-4444-555555555555|Ada}'
```

`message read`/`list` and `thread read`/`list` render the stored HTML with
`-O/--content-output-format` (default `markdown` in text mode, `keep` in `-j`
JSON mode so the raw Teams HTML survives): `keep`, `plain`, `html`, `markdown`,
or `pandoc:<fmt>` (`pandoc --from html --to <fmt>`).

```sh
# Read a message as Markdown — handy for piping into an LLM
xteams message read 19:abc@thread.tacv2 1699999999999 -O markdown
```

`-f/--content-format` sets input and output at once (mutually exclusive with
`-I`/`-O`). Extra pandoc flags are forwarded with `--pandoc-<option>`
(`--pandoc-standalone`, `--pandoc-css=water.css`, `--pandoc-metadata title=Doc`);
value-taking options may use a space or `=`, others use `=`. `pandoc` must be on
`PATH` for any `pandoc:` format.

### Calendar

Calendar commands need `xteams auth login`. Times are entered and shown in your
system time zone; pass `--timezone <IANA name>` (e.g. `--timezone Europe/London`)
to any `calendar` command to use another.

- **WHEN** is `now`, `today`, `tomorrow`, `yesterday`, `2026-12-10`,
  `2026-12-10 14:00` (or `2026-12-10T14:00`), or RFC 3339 with an offset
  (`2026-12-10T05:00:00Z`). A time without an offset is in the calendar time zone;
  one with an offset is an exact moment and is sent to Outlook in UTC — so for a recurring
  meeting, leave the offset off to keep it at the same local time across DST
  changes. All-day events take dates; their `--end` is the last day.
- **WHO** is an email address, or a name that people search must match to exactly
  one person.
- `calendar list` prints each event's id under it; `get`, `edit`, `delete`, and
  `rsvp` take that id. `--series` targets the whole recurring series of an
  occurrence.
- `new` and `edit` notify attendees right away (invites / updates).
- `--online` makes a Teams meeting; Teams can't turn that off again. Editing a
  Teams meeting's description keeps its join link.
- The description comes from `--content` (`--content -` reads stdin), in markdown
  by default (`-I` as for messages).

```sh
xteams calendar list --from today -d 1
xteams calendar list --range 2026-12-01..2026-12-07 --reverse
xteams calendar new --subject "Design review" --start "2026-12-10 14:00" --duration 1h \
  --attendee jane@contoso.com --online --content "**Agenda**: the new API"
xteams calendar edit <id> --start "2026-12-10 15:00"      # moves it, keeping its length
xteams calendar rsvp <id> tentative --comment "May be late"
```

### Examples

```sh
# Post a rich message to a channel (markdown by default)
xteams message new 19:abc@thread.tacv2 --content "**Deploying now**"

# Reply inside a thread
xteams message new 19:abc@thread.tacv2 --content "on it" --reply-to 1699999999999

# Machine-readable output for scripting
xteams -j message list 19:abc@thread.tacv2 -n 20 | jq '.[].imdisplayname'

# Read the exact message a Teams link points to (conversation + id from the link)
xteams message read 'https://teams.microsoft.com/l/message/19:abc@thread.tacv2/1699999999999?parentMessageId=1699999990000'

# React to that message — id comes from the link, you just add the emoji
xteams message react 'https://teams.microsoft.com/l/message/19:abc@thread.tacv2/1699999999999' heart
```

### Keychain prompt

On first run (and after each rebuild) macOS may ask permission to read the Teams
"Safe Storage" key from your login Keychain. Click **Always Allow** to stop the
prompt recurring.

## Output

- **Default** — concise, human-readable text.
- **`-j` / `--json`** — full structured JSON (all fields, no lossy formatting),
  intended for scripts and tooling.

## Extra features via `xteams auth login`

`team list/search`, `user search`, and `calendar` talk to service audiences
(`chatsvcagg.teams.microsoft.com`, `substrate.office.com`, Microsoft Graph) that
the desktop cookies don't cover. Run **`xteams auth login`** once — a
device-code sign-in you complete in your browser — and `xteams` caches a FOCI
**family refresh token** in `~/.local/state/xteams/token-cache.json` (the XDG
state dir, owner-only `0600`), then mints the per-audience tokens on demand
(silent for ~90 days). `xteams auth logout` forgets it.

If Microsoft refuses to renew a token (for example a Conditional Access
sign-in-frequency or MFA policy), `xteams` keeps the stored sign-in and reports
the refusal with its `AADSTS` code; `xteams auth status` lists which audiences
failed and the last refusal. Run `xteams auth login` again if the refusal
persists or the AADSTS code calls for re-authentication.

Once signed in, that refresh token also drives the **chat** commands (it can
mint the skypetoken itself), so a logged-in `xteams` needs **no cookies and no
running Teams app** — handy where Teams isn't installed. Without login, `xteams`
still works silently from the desktop cookies, limited to the
chat/message/thread/channel commands.

`team join` is still deferred: it is a write operation and its endpoint is unverified.

## Use your tokens with the m365 CLI

`xteams auth seed m365` seeds the [m365
CLI](https://github.com/pnp/cli-microsoft365)'s credential store from your
xteams sign-in, so `m365` can call Microsoft Graph without its own login:

```sh
xteams auth seed m365            # default: refresh — m365 self-renews (~90 days)
xteams auth seed m365 -t access  # access-only — a ~1 h token; re-run before it expires
```

Select the mode with `-t`/`--token-type` (default `refresh`):

- **`refresh`** (default) injects a refresh token into m365's MSAL cache, so
  m365 silently renews Graph tokens for the token's lifetime — seed once.
- **`access`** writes only a ~1-hour Graph access token; re-run before it
  expires (m365 has no refresh token to renew from in this mode).

The token carries the Teams client's Graph scopes (m365 commands needing a scope
Teams doesn't hold return HTTP 403), and only Microsoft Graph is seeded.
Requires `xteams auth login` first — then use m365 as usual, e.g. `m365 status`
or `m365 entra user get --id <guid>`. You don't need to use `m365 setup` or
`m365 login` if you seed m365 using this method.

## Use with AI coding agents (Agent Skill)

This repo ships an [Agent Skill](https://agentskills.io) that teaches AI coding
agents (Claude Code, Cursor, Codex, OpenCode, and others) how to drive `xteams`.
Install it with the [`skills`](https://skills.sh) CLI:

```sh
# Direct from the repo (reads skills/xteams/SKILL.md)
npx skills add boazy/xteams-cli

# Or via the published discovery endpoint (GitHub Pages)
npx skills add https://boazy.me/xteams-cli/
```

The skill lives in [`skills/xteams/SKILL.md`](skills/xteams/SKILL.md). The
discovery variant is served from `/.well-known/agent-skills/index.json` on
GitHub Pages, generated by `scripts/build-skills-site.py` and deployed by the
`Pages` workflow. The skill teaches the commands only — you still install the
`xteams` binary itself as above.

## How it works (short version)

1. Read and decrypt the Teams cookies from the local WebView profile using the
   macOS Keychain key.
2. Exchange the AAD token for a Skype token + regional endpoints via Teams'
   `authz`.
3. Call the internal chat service with the Skype token.
4. `xteams auth login` runs an OAuth device-code sign-in to obtain a FOCI family
   refresh token, cached (with the minted access tokens + skype session) in
   `~/.local/state/xteams/token-cache.json` (the XDG state dir). It mints
   per-audience tokens for `chatsvcagg`, `substrate`, and Microsoft Graph on
   demand — and can derive the skypetoken too, so when signed in even the chat
   commands run without cookies or the Teams app.

Full technical detail: [ARCHITECTURE.md](ARCHITECTURE.md).

## Security notes

- After `xteams auth login`, `xteams` caches your FOCI refresh token, the minted
  access tokens, and the derived skype session as plaintext JSON in
  `~/.local/state/xteams/token-cache.json` (the XDG state dir, owner-only
  `0600`) so later commands don't re-authenticate every time. Treat it like any
  other on-disk credential; `xteams auth logout` deletes it. (Cookie-only,
  not-logged-in usage keeps tokens in memory for the command.)
- Due to Apple constantly breaking how application signatures work in
  undocumented ways and making user experience miserable to open source apps not
  signed with Apple Develper IDs, we're not using the Keychain to store the
  referesh token. This has negative impact on security, but `xteams` is not
  behaving any differently from Microsoft CLI tools, which also store all their
  tokens in file. It gives you the same level of security as Microsoft's own
  official CLI tools.
- `auth seed m365` additionally writes a Graph token (and, in `refresh` mode,
  the refresh token) into the **m365 CLI's own credential store**
  (`~/.cli-m365-*.json`), also as plaintext JSON.
- It uses undocumented APIs and may stop working when Microsoft changes them.
- Respect your organization's policies.

## License

MIT
