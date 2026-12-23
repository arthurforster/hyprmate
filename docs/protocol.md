# offhand control protocol (version 1)

The compositor plugin listens on a Unix stream socket:

    $XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.offhand.sock   (mode 0600)

**One connection is one agent.** The agent appears on `hello`, and disappears
(buttons released, focus handed back, workspace released) when the connection closes.
A connection that never sends `hello` can only use the commands marked *(any)*.

## Lines

UTF-8, one message per line, terminated by `\n`. Values are percent-encoded: every byte
that is not `A-Z a-z 0-9 - _ . ~ / : ,` is written `%XX`.

    request   <id> <command> [key=value ...]          id: decimal number chosen by the client
    row       <id> + key=value ...                    zero or more, before the final reply
    success   <id> ok [key=value ...]
    failure   <id> err code=<code> msg=<text>
    event     * <event> [key=value ...]               unsolicited

Commands of one connection are queued and run strictly in order. They may be sent
without waiting for replies (pipelining). `stop` and `cancel` skip the queue.

Limits: 64 connections, 256 waiting commands per connection (more fail with `failed`), 1 MiB per
line. A client that leaves more than 8 MiB of replies unread is disconnected.

## Coordinates

All coordinates are **logical pixels relative to the top-left corner of the claimed
workspace's monitor** (decimals allowed). `scale` tells how many physical pixels a logical
pixel has; captured frames are in physical pixels (`px_w` x `px_h`).

## Commands

| command | arguments | reply / notes |
|---|---|---|
| `hello` | `name`, `color` (`rrggbb`, optional), `proto=1` | `proto version name color`. A name that is taken gets a number (`claude 2`). |
| `claim` | `ws` (any Hyprland workspace selector: `2`, `name:web`, `special:ai`, `empty`), `monitor` (optional name, only used if the workspace must be created) | `ws` (addressable name) `label` (display name) `monitor w h px_w px_h scale transform visible`. Creates the workspace if needed without showing it. A workspace belongs to at most one agent: else `err code=claimed`. Claiming another workspace releases the previous one. `empty` is Hyprland's idea of empty and may be the workspace the human is looking at. |
| `release` | | gives the workspace back |
| `info` | | same reply as `claim`, plus `x y` (agent pointer), `user_here` (0/1) |
| `windows` | | one row per window on the workspace, top-most first: `addr class title x y w h floating fullscreen xwayland pid focused` (`focused`: agent's keyboard focus) |
| `move` | `x y` | hover |
| `click` | `x y`, `button` (`left` `right` `middle` `back` `forward`), `count` (1..3), `mods` (`ctrl+shift`) | reply `win` (addr of the window with the keyboard focus) |
| `down` / `up` | `x y button` | long press / manual drag |
| `drag` | `path` = `x1,y1:x2,y2:...`, `button`, `mods`, `ms` (total duration) | |
| `scroll` | `x y dx dy` in wheel notches (positive `dy` = down), `mods` | |
| `type` | `text` | any Unicode; `\n` = Return, `\t` = Tab |
| `key` | `keys` = combos separated by spaces: `ctrl+l Return shift+Tab`, `hold` (ms, optional) | xkb keysym names, case-insensitive, plus `enter esc space del pgup pgdn up down left right backspace` |
| `focus` | `win` (addr) | keyboard focus of the agent, raises floating windows |
| `spawn` | `cmd` | starts a program whose windows open on the agent's workspace; reply `pid` |
| `close` | `win` | asks the window to close |
| `settle` | `quiet` (ms, default 60), `min` (ms, default 40), `timeout` (ms, default 800) | replies once no surface on the workspace committed for `quiet` ms: `settled` (0/1) `waited` (ms) |
| `mark` | `x y w h`, `text`, `ms` (default 4000), `shape` (`box` `circle` `arrow`) | draws a note for the human on screen; not part of captures. Cut to the monitor and 500 bytes of text; at most 32 per workspace, the oldest go first |
| `subscribe` | `events` = comma list of `dirty,cursor,window` | |
| `status` *(any)* | | one row per agent: `name color ws monitor x y paused busy`; final `stopped` (0/1) |
| `watch` *(any)* | `ws` | read-only: subscribes this connection to `dirty`, `cursor`, `window` events of that workspace |
| `stop` *(any)* | | halts all agents, cancels queued commands, releases buttons |
| `resume` *(any)* | | |
| `cancel` | | cancels this agent's running and queued commands |

Input replies (`move` … `focus`) contain `user=1` when the command had to wait because the
human was using this workspace. They are sent after the last event went to the application.

## Error codes

`proto` malformed request · `noclaim` no workspace claimed · `claimed` workspace belongs to
another agent · `nowindow` nothing at that position / unknown window · `outside` coordinates
outside the monitor · `busy` the human holds a button, a locked pointer (games) or the X11
focus that the action needs, or is typing in the same application ·
`locked` the session is locked · `stopped` the human pressed stop · `cancelled` · `nokey`
unknown key name · `noworkspace` bad workspace selector · `failed` other.

## Events

`user` and `geometry` are sent to the agent of the workspace, `stopped` and `resumed` to every
connection, the others only after `subscribe` or `watch`.

| event | values |
|---|---|
| `dirty` | something on the workspace changed (at most every ~8 ms) |
| `cursor` | `x y pressed name color` |
| `window` | `what` (`open` `close`), `addr class title` |
| `user` | `active` (0/1): the human started / stopped using this workspace |
| `stopped` / `resumed` | |
| `geometry` | same values as the `claim` reply, when monitor, size, scale or visibility changed |
