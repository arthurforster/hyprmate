# Security

Please report security problems privately through GitHub:
[Report a vulnerability](../../security/advisories/new) (repository page, *Security*, *Report a
vulnerability*). Do not open a public issue.

Helpful are the version (`hyprmate --version`), the output of `hyprmate doctor`, and the steps that show the
problem. Only the newest version gets fixes.

## What counts

Hyprmate gives an agent the rights of the user who starts it, and any program of that user may use the
control socket. That is intended and described in the [README](README.md#security).

Security problems are, for example:

- another user can reach the control socket
- an agent acts outside its workspace, on a locked session, or although the user pressed stop
- input on the socket, or the windows of a program, can crash Hyprland or run code in it
- pictures show more than the workspace of the agent
