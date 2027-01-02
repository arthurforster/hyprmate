<div align="center">

<img src="../assets/logo.svg" width="112" alt="">

# Hyprmate

**KI-Agenten mit eigener Maus und eigener Tastatur in deiner [Hyprland](https://hypr.land)-Sitzung.<br>Deine bleiben frei.**

[![CI](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml)
[![Hyprland 0.57.2](https://img.shields.io/badge/Hyprland-0.57.2-89b4fa)](#voraussetzungen)
[![MCP](https://img.shields.io/badge/MCP-server-ff7a45)](https://modelcontextprotocol.io)
[![MIT](https://img.shields.io/badge/license-MIT-3ecf8e)](../../LICENSE)

[English](../../README.md) · **Deutsch** · [Español](README.es.md) · [Français](README.fr.md) ·
[Português](README.pt-BR.md) · [Русский](README.ru.md) · [简体中文](README.zh-CN.md) ·
[日本語](README.ja.md)

<img src="../assets/demo.webp" width="860" alt="Du schreibst Code, während ein Agent auf einem anderen Workspace ein Formular ausfüllt, live gezeigt in einem kleinen Fenster">

Du schreibst Code, während ein Agent auf Workspace 2 eine Reise plant, live gezeigt mit `hyprmate view`.<br>Bild für Bild in einer virtuellen Maschine gefilmt, das Tempo ist also nicht das echte.

[Installation](#installation) · [Erste Schritte](#erste-schritte) · [Befehle](#befehle) · [Einstellungen](#einstellungen) · [So funktioniert es](#so-funktioniert-es) · [Sicherheit](#sicherheit)

</div>

Hyprmate gibt KI-Agenten eine eigene Maus, eine eigene Tastatur und ein Live-Bild in deiner laufenden
[Hyprland](https://hypr.land)-Sitzung, jedem auf einem eigenen Workspace. Deine Maus, deine Tastatur und
dein Fokus bleiben bei dir: Du arbeitest weiter, während ein Agent woanders klickt und tippt.

*Übersetzung. Maßgeblich ist die englische Fassung.*

> [!NOTE]
> Stand: frühe Version für Hyprland 0.57.2. Bisher in einer virtuellen Maschine und auf einem Rechner mit
> AMD-Grafik getestet ([Bericht](../reports/hardware-radeon-780m-rx7600m.md)). Weitere
> [Berichte](../hardware.md) sind willkommen.

## Was es kann

- 🖱️ **Arbeitet im Hintergrund.** Klickt, zieht, scrollt und tippt auf einem Workspace, der nicht sichtbar sein muss.
- 👀 **Sieht, was er tut.** Ein Bild nach jedem Schritt, für kleine Schrift auch Ausschnitte in voller Auflösung.
- 🪟 **Nutzt deine Programme.** Wayland- und X11-Fenster samt Menüs und Auswahllisten.
- 📋 **Fügt ein, statt zu tippen.** Lange Texte, Bilder und Dateien kommen in einem Schritt an, ohne deine Zwischenablage anzutasten.
- 👥 **Arbeitet im Team.** Mehrere Agenten gleichzeitig, jeder mit eigenem Workspace, farbigem Zeiger und Namen.
- ✋ **Lässt dir den Vortritt.** Benutzt du selbst den Workspace eines Agenten, wartet er, bis du fertig bist.
- 🎯 **Zeigt dir etwas.** Mit einem Rahmen, Kreis oder Pfeil auf deinem Bildschirm.
- 🛑 **Hält sofort an.** Eine Taste stoppt alle Agenten, ganz ohne Einrichtung.
- 📍 **Erscheint in deiner Leiste.** Ein Symbol zeigt, wer wo arbeitet. Ein Klick stoppt alle Agenten, das Menü öffnet die Live-Ansicht.
- 🎬 **Lässt sich beobachten.** Live in einem Fenster (`hyprmate view`), als Video (`hyprmate record`) oder als Bild (`hyprmate shot`).

Es besteht aus einem Hyprland-Plugin und einem Programm, `hyprmate`. Das Programm ist ein
[MCP](https://modelcontextprotocol.io)-Server für Claude Code und jeden anderen MCP-Client.

## Voraussetzungen

- Hyprland **0.57.2**, genau diese Version
- Arch Linux, CachyOS oder eine andere Distribution mit Compiler, Rust 1.88 oder neuer und den
  Hyprland-Headern
- `ffmpeg`, nur für `hyprmate record`

## Installation

Nimm **einen** der beiden Wege.

> [!IMPORTANT]
> Ein Hyprland-Plugin ist Code, der in deinem Desktop läuft. Lies ihn also
> vorher oder vertraue dem Autor.

### Als Paket (Arch, CachyOS)

Installiert beide Teile. Das Paket ist noch nicht im AUR, deshalb baust du es aus diesem Repository:

```sh
sudo pacman -S --needed base-devel git
git clone https://github.com/arthurforster/Hyprmate.git hyprmate
cd hyprmate/packaging
makepkg -si
```

### Mit hyprpm

```sh
sudo pacman -S --needed base-devel git rust hyprpm
hyprpm update
hyprpm add https://github.com/arthurforster/Hyprmate
hyprpm enable hyprmate
cargo install --locked --git https://github.com/arthurforster/Hyprmate hyprmate
```

`cargo` legt das Programm in `~/.cargo/bin` ab, dieser Ordner muss in deinem `PATH` stehen.

## Einrichten

Ein einziger Befehl, in einem Terminal in Hyprland:

```sh
hyprmate setup
```

Er zeigt alles, was er tut:

- Hyprland lädt das Plugin, sofort und bei jeder Anmeldung. Dafür bekommt `~/.config/hypr/hyprland.lua`
  nach einer Sicherung eine Zeile, die die neue Datei `hyprmate.lua` daneben lädt.
- Claude Code bekommt den MCP-Server, für alle deine Projekte. Auch das Claude Code in der Desktop-App
  wird gefunden.
- Zum Schluss prüft er die Installation und nennt alles, was fehlt, und wie du es behebst. `hyprmate doctor`
  macht dieselbe Prüfung jederzeit.

`hyprmate setup --dry-run` zeigt die Änderungen nur an, `hyprmate setup --undo` nimmt sie zurück.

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

## Befehle

| Befehl | Was er tut |
|---|---|
| `hyprmate setup` | Plugin bei jeder Anmeldung laden und Claude Code verbinden |
| `hyprmate view 2` | Workspace 2 live in einem Fenster ansehen, `q` schließt es |
| `hyprmate record 2 -o film.mp4` | Workspace 2 als Video aufnehmen |
| `hyprmate shot 2` | Ein Bild von Workspace 2 speichern |
| `hyprmate status` | Zeigen, welche Agenten wo arbeiten |
| `hyprmate stop`, `hyprmate resume` | Alle Agenten stoppen, weiterarbeiten lassen |
| `hyprmate doctor` | Installation prüfen und sagen, wie sich Fehlendes beheben lässt |
| `hyprmate mcp` | Der MCP-Server, Claude Code startet ihn selbst |

`hyprmate --help` zeigt alle Optionen.

## Stopptaste

**Super + Umschalt + Escape** hält alle Agenten sofort an und lässt alles los, was sie gerade gedrückt
halten. Noch einmal gedrückt, dürfen sie weitermachen. Die Taste ist da, sobald das Plugin geladen ist,
auch auf dem Sperrbildschirm.

Benutzt deine eigene Konfiguration diese Kombination schon, bleibt sie deine, und Hyprmate sagt dir das.
Eine andere wählst du mit der Einstellung `stop_key`. Im Terminal gibt es `hyprmate stop` und
`hyprmate resume`, für eigene Tasten `hl.plugin.hyprmate.stop()`, `resume()` und `toggle()`. Programme, die
ein Agent gestartet hat, laufen weiter.

## Symbol in der Leiste

Solange ein Agent verbunden ist, erscheint im Infobereich deiner Leiste ein kleiner Mauszeiger in seiner
Farbe. Sind die Agenten gestoppt, wird daraus ein rotes Stoppschild. Ein Klick stoppt alle Agenten oder
lässt sie weiterarbeiten, das Menü zeigt, wer auf welchem Workspace arbeitet, und öffnet die Live-Ansicht.
Einzurichten ist nichts: `hyprmate mcp` zeigt das Symbol selbst an, und ohne Agenten verschwindet es. Jede
Leiste mit einem Infobereich für StatusNotifierItem kann es anzeigen, zum Beispiel Waybar und Noctalia.
Ein mit
`hyprmate mcp --no-tray` gestarteter Server zeigt es nicht an.

<details>
<summary>Leisten ohne Infobereich oder eine eigene Anzeige</summary>

Für Leisten ohne Infobereich oder eine eigene Anzeige gibt `hyprmate status --watch --json` bei jeder
Änderung eine Zeile aus, im Format eines eigenen Waybar-Moduls:

```json
"custom/hyprmate": {
    "exec": "hyprmate status --watch --json",
    "return-type": "json",
    "format": "agents: {text}",
    "hide-empty-text": true,
    "on-click": "hyprctl hyprmate toggle"
}
```

</details>

## Einstellungen

Plugin, in `~/.config/hypr/hyprmate.lua` oder `hyprland.lua`, hier mit den Vorgabewerten:

```lua
if hl.plugin.hyprmate then
    hl.config({ plugin = { hyprmate = {
        glide_ms    = 140,  -- so lange gleitet ein sichtbarer Zeiger über 600 px, 0 = springen
        grace_ms    = 1200, -- so lange wartet ein Agent, nachdem du seinen Workspace benutzt hast
        show_cursor = 1,    -- die Zeiger der Agenten zeichnen
        show_label  = 1,    -- mit ihren Namen
        cursor_size = 26,
        stop_key    = "SUPER + SHIFT + Escape", -- "" = keine Taste
    } } })
end
```

`hyprmate mcp` kennt `--max-edge N` (längste Seite der Bilder, Vorgabe 1568, 0 = volle Größe),
`--quality N` (JPEG, Vorgabe 80) und `--everything` (Bilder mit Hintergrund, Leisten und
Benachrichtigungen). Kleinere Bilder kosten weniger Tokens.

<details>
<summary>Falls du <code>ecosystem.enforce_permissions</code> nutzt</summary>

Hast du `ecosystem.enforce_permissions` eingeschaltet, brauchen das Plugin und die Bilder Regeln (mit
hyprpm und cargo die Pfade anpassen) und einen Neustart von Hyprland:

```lua
hl.permission("/usr/lib/hyprmate/hyprmate.so", "plugin", "allow")
hl.permission("/usr/bin/hyprmate", "screencopy", "allow")
```

Mit der zweiten Regel kann jedes Programm deines Benutzers Bilder vom Bildschirm machen, indem es
`hyprmate` startet, ohne dass Hyprland dich fragt.

</details>

## Nach einem Hyprland-Update

Ein Plugin passt nur zu der Hyprland-Version, für die es gebaut wurde. Nach einem Update lädt Hyprland das
alte nicht mehr und meldet das. Deiner Sitzung schadet das nicht, aber Agenten können erst wieder
arbeiten, wenn du es neu gebaut hast:

- Paket: `git pull` im geklonten Ordner, dann `makepkg -Cfsi` in `packaging`
- hyprpm: `hyprpm update`

Danach einmal ab- und wieder anmelden. Hat das neue Hyprland etwas geändert, was das Plugin braucht,
schlägt der Bau fehl, bis es eine neue Version von Hyprmate gibt.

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

## Vergleich mit anderen Wegen

| | Hyprmate | Eingabewerkzeuge (ydotool, wtype) | Verschachtelter Compositor oder VM |
|---|---|---|---|
| Du kannst nebenher weiterarbeiten | ja | nein, sie bedienen deinen Zeiger oder dein aktives Fenster | ja |
| Nutzt deine offenen Fenster und Anmeldungen | ja | ja | nein, Programme werden eigens gestartet |
| Agent ist von deiner Sitzung getrennt | nein | nein | teilweise, bei einer VM ganz |
| Läuft mit anderen Compositoren | nein | ja | ja |
| Übersteht ein Hyprland-Update | nein, das Plugin muss neu gebaut werden | ja | ja |
| Ein Fehler kann deine Sitzung abstürzen lassen | ja, es ist ein Plugin | nein | nein |

## Grenzen

- **Zwischenablage:** Ein Agent hat seine eigene, außer in X11-Programmen: Was er dort kopiert, ersetzt
  deine, und statt einzufügen muss er tippen.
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

> [!WARNING]
> **Ein Agent handelt als du.** Er kann jedes Programm mit deinen Rechten starten und an alles heran, woran
> deine Programme herankommen. Hyprmate schottet nichts ab. Nimm für Aufgaben, denen du nicht traust, eine
> virtuelle Maschine oder ein eigenes Benutzerkonto.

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
