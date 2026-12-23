# Hyprmate

Hyprmate gibt KI-Agenten eine eigene Maus, eine eigene Tastatur und ein Live-Bild in deiner laufenden
[Hyprland](https://hypr.land)-Sitzung, jedem auf einem eigenen Workspace. Deine Maus, deine Tastatur und
dein Fokus bleiben bei dir: Du arbeitest weiter, während ein Agent woanders klickt und tippt.

[English](../../README.md) · **Deutsch** · [Español](README.es.md) · [Français](README.fr.md) ·
[Português](README.pt-BR.md) · [Русский](README.ru.md) · [简体中文](README.zh-CN.md) ·
[日本語](README.ja.md)

*Übersetzung. Maßgeblich ist die englische Fassung.*

Stand: frühe Version für Hyprland 0.57.2. Bisher in einer virtuellen Maschine und auf einem Rechner mit
AMD-Grafik getestet ([Bericht](../reports/hardware-radeon-780m-rx7600m.md)). Weitere
[Berichte](../hardware.md) sind willkommen.

## Was es kann

- Klicken, ziehen, scrollen, beliebigen Unicode-Text tippen und Tastenkombinationen drücken, auf einem
  Workspace, der nicht sichtbar sein muss
- Nach jedem Schritt ein Bild liefern, für kleine Schrift auch Ausschnitte in voller Auflösung
- Mit den Programmen arbeiten, die du ohnehin nutzt: Wayland- und X11-Fenster samt Menüs und
  Auswahllisten
- Mehrere Agenten gleichzeitig, jeder auf einem Workspace, mit eigenem farbigem Zeiger und Namen
- Dir Vorrang lassen: Benutzt du selbst den Workspace eines Agenten, wartet er, bis du fertig bist
- Dir etwas mit Rahmen, Kreis oder Pfeil auf dem Bildschirm zeigen
- Alle Agenten mit einer Taste anhalten
- Einen Workspace live in einem Fenster zeigen (`hyprmate view`), aufnehmen (`hyprmate record`) oder als
  Bild speichern (`hyprmate shot`)

Es besteht aus einem Hyprland-Plugin und einem Programm, `hyprmate`. Das Programm ist ein
[MCP](https://modelcontextprotocol.io)-Server für Claude Code und jeden anderen MCP-Client.

## Vergleich mit anderen Wegen

| | Hyprmate | Eingabewerkzeuge (ydotool, wtype) | Verschachtelter Compositor oder VM |
|---|---|---|---|
| Du kannst nebenher weiterarbeiten | ja | nein, sie bedienen deinen Zeiger oder dein aktives Fenster | ja |
| Nutzt deine offenen Fenster und Anmeldungen | ja | ja | nein, Programme werden eigens gestartet |
| Agent ist von deiner Sitzung getrennt | nein | nein | teilweise, bei einer VM ganz |
| Läuft mit anderen Compositoren | nein | ja | ja |
| Übersteht ein Hyprland-Update | nein, das Plugin muss neu gebaut werden | ja | ja |
| Ein Fehler kann deine Sitzung abstürzen lassen | ja, es ist ein Plugin | nein | nein |

## Voraussetzungen

- Hyprland **0.57.2**, genau diese Version
- Arch Linux, CachyOS oder eine andere Distribution mit Compiler, Rust 1.88 oder neuer und den
  Hyprland-Headern
- `ffmpeg`, nur für `hyprmate record`

## Installation

Nimm **einen** der beiden Wege. Ein Hyprland-Plugin ist Code, der in deinem Desktop läuft. Lies ihn also
vorher oder vertraue dem Autor.

### Als Paket (Arch, CachyOS)

Installiert beide Teile. Das Paket ist noch nicht im AUR, deshalb baust du es aus diesem Repository:

```sh
sudo pacman -S --needed base-devel git
git clone https://github.com/arthurforster/Hyprmate.git hyprmate
cd hyprmate/packaging
makepkg -si
```

Dann kommt diese Zeile in deine Hyprland-Konfiguration, `~/.config/hypr/hyprland.lua`. Das Plugin wird
geladen, sobald du die Datei speicherst, und danach bei jeder Anmeldung.

```lua
hl.plugin.load("/usr/lib/hyprmate/hyprmate.so")
```

### Mit hyprpm

```sh
sudo pacman -S --needed base-devel git rust hyprpm
hyprpm update
hyprpm add https://github.com/arthurforster/Hyprmate
hyprpm enable hyprmate
cargo install --locked --git https://github.com/arthurforster/Hyprmate hyprmate
```

`cargo` legt das Programm in `~/.cargo/bin` ab, dieser Ordner muss in deinem `PATH` stehen. Damit das
Plugin bei jeder Anmeldung geladen wird, kommt in `~/.config/hypr/hyprland.lua`:

```lua
hl.on("hyprland.start", function() hl.exec_cmd("hyprpm reload") end)
```

### Prüfen

```sh
hyprmate doctor
```

Das nennt alles, was fehlt, und wie du es behebst.

### Nach einem Hyprland-Update

Ein Plugin passt nur zu der Hyprland-Version, für die es gebaut wurde. Nach einem Update lädt Hyprland das
alte nicht mehr und meldet das. Deiner Sitzung schadet das nicht, aber Agenten können erst wieder
arbeiten, wenn du es neu gebaut hast:

- Paket: `git pull` im geklonten Ordner, dann `makepkg -Cfsi` in `packaging`
- hyprpm: `hyprpm update`

Danach einmal ab- und wieder anmelden. Hat das neue Hyprland etwas geändert, was das Plugin braucht,
schlägt der Bau fehl, bis es eine neue Version von Hyprmate gibt.

## Verbinden

Claude Code, für alle deine Projekte:

```sh
claude mcp add --scope user hyprmate -- hyprmate mcp
```

Jeder andere MCP-Client: `hyprmate mcp` als stdio-Server starten.

## Erste Schritte

Starte eine neue Claude-Code-Sitzung und gib einen Auftrag:

> Nimm hyprmate: Öffne auf einem leeren Workspace einen Texteditor, schreib ein kurzes Gedicht und zeig mir
> das Ergebnis.

> Schau dir auf Workspace 2 das offene Fenster an und sag mir, was darin steht.

Claude Code fragt vor jedem Werkzeug nach, bis du es erlaubst. Zum Zuschauen startest du `hyprmate view` in
einem Terminal oder wechselst einfach auf den Workspace.

Für das Web gibst du jedem Agenten am besten ein eigenes Browserprofil. Sonst öffnet sich die Seite
womöglich in dem Browser, den du gerade benutzt:

> Nimm hyprmate auf einem leeren Workspace, starte
> `chromium --user-data-dir=$HOME/.local/share/hyprmate/chromium` und sieh nach, wie das Wetter wird.

## Stopptaste

Das kommt in `~/.config/hypr/hyprland.lua`. Die Taste hält alle Agenten sofort an und lässt alles los, was
sie gerade gedrückt halten. Noch einmal gedrückt, dürfen sie weitermachen.

```lua
hl.bind("SUPER + SHIFT + Escape", function() hl.plugin.hyprmate.toggle() end)
```

Es gibt auch `hl.plugin.hyprmate.stop()` und `hl.plugin.hyprmate.resume()`, und im Terminal `hyprmate stop`
und `hyprmate resume`. Programme, die ein Agent gestartet hat, laufen weiter.

Hyprland 0.57 liest die alte `hyprland.conf` nicht mehr, deshalb gibt es nur die Lua-Form.

## Einstellungen

Plugin, in `hyprland.lua`, hier mit den Vorgabewerten:

```lua
if hl.plugin.hyprmate then
    hl.config({ plugin = { hyprmate = {
        glide_ms    = 140,  -- so lange gleitet ein sichtbarer Zeiger über 600 px, 0 = springen
        grace_ms    = 1200, -- so lange wartet ein Agent, nachdem du seinen Workspace benutzt hast
        show_cursor = 1,    -- die Zeiger der Agenten zeichnen
        show_label  = 1,    -- mit ihren Namen
        cursor_size = 26,
    } } })
end
```

Hast du `ecosystem.enforce_permissions` eingeschaltet, brauchen das Plugin und die Bilder Regeln (mit
hyprpm und cargo die Pfade anpassen) und einen Neustart von Hyprland:

```lua
hl.permission("/usr/lib/hyprmate/hyprmate.so", "plugin", "allow")
hl.permission("/usr/bin/hyprmate", "screencopy", "allow")
```

Mit der zweiten Regel kann jedes Programm deines Benutzers Bilder vom Bildschirm machen, indem es
`hyprmate` startet, ohne dass Hyprland dich fragt.

`hyprmate mcp` kennt `--max-edge N` (längste Seite der Bilder, Vorgabe 1568, 0 = volle Größe),
`--quality N` (JPEG, Vorgabe 80) und `--everything` (Bilder mit Hintergrund, Leisten und
Benachrichtigungen). Kleinere Bilder kosten weniger Tokens. `hyprmate --help` zeigt alle Befehle.

## So funktioniert es

```mermaid
flowchart LR
    You([Deine Maus und Tastatur]) --> Yours[Deine Fenster]
    Agent[Claude Code oder ein anderer MCP-Client] <-->|MCP| Driver[hyprmate mcp]
    subgraph Hyprland
        Yours
        Plugin[Hyprmate-Plugin] -->|eigener Zeiger, eigene Tastatur| Theirs[Fenster auf dem Workspace des Agenten]
    end
    Driver -->|Unix-Socket| Plugin
    Theirs -->|Bilder| Driver
```

Das Plugin schickt Maus- und Tastaturereignisse direkt an die Fenster auf dem Workspace des Agenten, ohne
Zeiger und Fokus der Sitzung zu bewegen. Es meldet auch, wann die Fenster fertig gezeichnet haben. So macht
das Programm das nächste Bild im richtigen Moment, statt eine feste Zeit zu warten. Passiert nichts, wird
auch nichts aufgenommen. Das [Protokoll](../protocol.md) zwischen beiden Teilen ist dokumentiert
(englisch).

## Grenzen

- **Zwischenablage:** Ein Agent hat seine eigene, außer in X11-Programmen: Was er dort kopiert, ersetzt
  deine.
- **Ziehen und Ablegen** von einem Programm in ein anderes können Agenten nicht. Ziehen innerhalb eines
  Fensters geht.
- **X11-Programme** teilen sich einen einzigen Tastaturfokus. Bist du in einem anderen X11-Fenster, kann
  ein Agent nicht in seines tippen und muss warten.
- **Dasselbe Programm für dich und einen Agenten:** Gehören beide Fenster zu einem Prozess, verliert der
  Agent Hover-Effekte, sobald du die Maus bewegst, und ihr teilt euch eventuell eine Zwischenablage.
  Getrennte Browserprofile vermeiden das.
- **Der Bildschirm muss an sein.** Ist er abgeschaltet (DPMS), gibt es keine Bilder.
- **Eine gesperrte Sitzung** können Agenten nicht benutzen.
- **Tempo:** Die meiste Zeit braucht das KI-Modell zum Nachdenken, nicht Hyprmate. Das Modell bekommt
  einzelne Bilder, das Live-Video ist für Menschen. Was Hyprmate selbst kostet, ist für das
  [Plugin](../performance-plugin.md) und das [Programm](../performance-driver.md) gemessen (englisch).

## Sicherheit

- **Ein Agent handelt als du.** Er kann jedes Programm mit deinen Rechten starten und an alles heran, woran
  deine Programme herankommen. Hyprmate schottet nichts ab. Nimm für Aufgaben, denen du nicht traust, eine
  virtuelle Maschine oder ein eigenes Benutzerkonto.
- **Bilder verlassen deinen Rechner.** Bilder vom Workspace des Agenten, Fenstertitel und getippter Text
  gehen an deinen KI-Anbieter. Hyprmate selbst baut keine Netzwerkverbindungen auf.
- **Text auf dem Bildschirm kann versuchen, dem Agenten Befehle zu geben.** Hyprmate sagt dem Modell, dass
  es solchen Text nur als Inhalt behandeln soll, eine Garantie ist das nicht. Sei vorsichtig bei Webseiten
  und E-Mails und lass die Rückfragen deines MCP-Clients eingeschaltet.
- **Das Plugin läuft in Hyprland.** Ein Fehler darin kann deine Sitzung abstürzen lassen.
- **Der Steuer-Socket** ist nur für deinen Benutzer offen (Modus 0600). Jedes Programm deines Benutzers kann
  ihn verwenden.

Sicherheitsprobleme bitte so melden, wie es in [SECURITY.md](../../SECURITY.md) steht.

## Mehr

Auf Englisch: [Protokoll](../protocol.md) · [Testen](../testing.md) · [Qualität](../quality.md) ·
[Mitmachen](../../CONTRIBUTING.md) · [Änderungen](../../CHANGELOG.md)

Lizenz: [MIT](../../LICENSE).
