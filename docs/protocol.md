# hyprmate control protocol (version 1)

The compositor plugin listens on a Unix stream socket:

    $XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.hyprmate.sock   (mode 0600)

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

Limits: 64 connections, 256 waiting commands with together 4 MiB per connection (more fail with
`failed`), 1 MiB and 16 arguments per line. A client that leaves more than 8 MiB of replies unread is disconnected.

## Coordinates

All coordinates are **logical pixels relative to the top-left corner of the claimed
workspace's monitor** (decimals allowed). `scale` tells how many physical pixels a logical
pixel has; captured frames are in physical pixels (`px_w` x `px_h`).

## Commands

| command | arguments | reply / notes |
|---|---|---|
| `hello` | `name`, `color` (`rrggbb`, optional), `proto=1` (other versions are refused) | `proto version name color stopped` (0/1). A name that is taken gets a number (`claude 2`). |
| `claim` | `ws` (any Hyprland workspace selector: `2`, `name:web`, `special:ai`, `empty`), `monitor` (optional name, only used if the workspace must be created) | `ws` (addressable name) `label` (display name) `monitor w h px_w px_h scale transform visible`. Creates the workspace if needed without showing it. A workspace belongs to at most one agent: else `err code=claimed`. Claiming another workspace releases the previous one. `empty` is Hyprland's idea of empty and may be the workspace the human is looking at. |
| `release` | | gives the workspace back |
| `info` | | same reply as `claim`, plus `x y` (agent pointer), `user_here` (0/1) |
| `windows` | | one row per window on the workspace, top-most first: `addr class title x y w h floating fullscreen xwayland pid focused` (`focused`: agent's keyboard focus) |
| `move` | `x y` | hover |
| `click` | `x y`, `button` (`left` `right` `middle` `back` `forward`), `count` (1..3), `mods` (`ctrl+shift`) | reply `win` (addr of the window with the keyboard focus) |
| `down` / `up` | `x y button` | long press / manual drag |
| `drag` | `path` = `x1,y1:x2,y2:...`, `button`, `mods`, `ms` (total duration, default 250, at most 10000) | |
| `scroll` | `x y dx dy` in wheel notches (positive `dy` = down), `mods` | |
| `type` | `text` | any Unicode; `\n`, `\r` and `\r\n` = Return, `\t` = Tab. Stops with `nowindow` if the window closes or a new window takes the focus in the middle |
| `paste` | `text`, or `file` (absolute path) and/or `data` (path of a readable file of at most 64 MiB with the content itself) with `mime` (`image/png`); `keys` (one combo, default `ctrl+v`; terminals use `ctrl+shift+v`) | puts the content into the agent's own clipboard, presses the keys and waits until the program has fetched it: reply `taken` (0: nobody asked for it within 3 s). `file` is offered as a link, like a file manager does. With both, the program chooses. Fails with `failed` in X11 programs, which only know the human's clipboard |
| `key` | `keys` = combos separated by spaces: `ctrl+l Return shift+Tab`, `hold` (ms, optional, at most 10000) | xkb keysym names, case-insensitive (a single letter alone is not: `A` is shift+a, but `ctrl+A` is `ctrl+a`), plus `enter esc space del pgup pgdn up down left right backspace` |
| `focus` | `win` (addr) | keyboard focus of the agent, raises floating windows. Clicking a window does the same, and a new window of the agent gets it by itself. If the window that had it closes, `type` and `key` fail with `nowindow` until another one is chosen |
| `spawn` | `cmd` | starts a program whose windows open on the agent's workspace; reply `pid` |
| `close` | `win` | asks the window to close |
| `settle` | `quiet` (ms, default 60), `min` (ms, default 40), `timeout` (ms, default 800) | replies once no surface on the workspace committed for `quiet` ms: `settled` (0/1) `waited` (ms) |
| `mark` | `x y w h` (size default 60), `text`, `ms` (default 4000, 100 to 60000), `shape` (`box` `circle` `arrow`) | draws a note for the human on screen; not part of captures. Cut to the monitor and 500 bytes of text; at most 32 per workspace and together no larger than four monitors, the oldest go first |
| `subscribe` *(any)* | `events` = comma list of `dirty,cursor,window,agents` | |
| `status` *(any)* | | one row per agent: `name color ws monitor x y paused busy`; final `stopped` (0/1), `stop_key` (as in the configuration) and `stop_key_state`: `active`, `off`, `taken` (the user's configuration uses it) or `invalid` |
| `watch` *(any)* | `ws` | read-only: subscribes this connection to `dirty`, `cursor`, `window` and `geometry` events of that workspace; the current `cursor` comes right away. Reply `ws` |
| `stop` *(any)* | | halts all agents, cancels queued commands, releases buttons |
| `resume` *(any)* | | |
| `cancel` | | cancels this agent's running and queued commands, releases buttons and keys |

Input replies (`move` … `focus`) contain `user=1` when the command had to wait because the
human was using this workspace; after 20 s they fail with `busy`. They are sent after the last event went to the application.

## Error codes

`proto` malformed request · `noclaim` no workspace claimed · `claimed` workspace belongs to
another agent · `nowindow` nothing at that position / unknown window · `outside` coordinates
outside the monitor · `busy` somebody else needs the same thing right now, `msg` says
who: the human uses this workspace, holds a button, a locked pointer (games) or the X11 focus, or types
in the same application; another agent does; the X server does not answer; the human took the application or window during a drag ·
`locked` the session is locked (also for `windows`, as titles can be private) · `stopped` the human pressed stop, also before the plugin was last loaded in this session · `cancelled` · `nokey`
unknown key name · `noworkspace` bad workspace selector · `failed` other.

## Events

`user` and `geometry` are sent to the agent of the workspace (`geometry` also after `watch`), `stopped` and `resumed` to every
connection, the others only after `subscribe` or `watch`.

| event | values |
|---|---|
| `dirty` | something on the workspace changed (at most every ~8 ms) |
| `cursor` | `x y pressed name color` |
| `window` | `what` (`open` `close`), `addr class title` (no title while the session is locked) |
| `user` | `active` (0/1): the human started / stopped using this workspace |
| `stopped` / `resumed` | |
| `agents` | an agent came or went, changed its workspace, or began or ended to wait for the human: ask for `status` again |
| `geometry` | same values as the `claim` reply, when monitor, size, scale or visibility changed |
