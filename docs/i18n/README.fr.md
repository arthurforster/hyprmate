<div align="center">

<img src="../assets/logo.svg" width="112" alt="">

# Hyprmate

**Des agents IA avec leur propre souris et leur propre clavier dans votre session [Hyprland](https://hypr.land).<br>Les vôtres restent libres.**

[![CI](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml)
[![Hyprland 0.57.2](https://img.shields.io/badge/Hyprland-0.57.2-89b4fa)](#prérequis)
[![MCP](https://img.shields.io/badge/MCP-server-ff7a45)](https://modelcontextprotocol.io)
[![MIT](https://img.shields.io/badge/license-MIT-3ecf8e)](../../LICENSE)

[English](../../README.md) · [Deutsch](README.de.md) · [Español](README.es.md) · **Français** ·
[Português](README.pt-BR.md) · [Русский](README.ru.md) · [简体中文](README.zh-CN.md) · [日本語](README.ja.md)

<img src="../assets/demo.webp" width="860" alt="Vous écrivez du code pendant qu'un agent remplit un formulaire sur un autre espace de travail, affiché en direct dans une petite fenêtre">

Vous écrivez du code pendant qu'un agent prépare un voyage sur l'espace de travail 2, affiché en direct avec `hyprmate view`.<br>Filmé image par image dans une machine virtuelle : la vitesse n'est donc pas la vraie.

[Installation](#installation) · [Première utilisation](#première-utilisation) · [Commandes](#commandes) · [Options](#options) · [Fonctionnement](#fonctionnement) · [Sécurité](#sécurité)

</div>

Hyprmate donne aux agents IA leur propre souris, leur propre clavier et une image en direct dans votre
session [Hyprland](https://hypr.land) en cours, chacun sur son propre espace de travail. Votre souris,
votre clavier et votre focus restent à vous : vous continuez à travailler pendant qu'un agent clique et
tape du texte ailleurs.

*Ceci est une traduction. La version anglaise fait foi.*

> [!NOTE]
> État : version préliminaire pour Hyprland 0.57.2. Testée jusqu'ici dans une machine virtuelle et
> sur un ordinateur à carte graphique AMD ([rapport](../reports/hardware-radeon-780m-rx7600m.md)). D'autres
> [rapports](../hardware.md) sont les bienvenus.

## Ce qu'Hyprmate sait faire

- 🖱️ **Travaille en arrière-plan.** Clique, fait glisser, fait défiler et tape sur un espace de travail qui n'a pas besoin d'être visible.
- 👀 **Voit ce qu'il fait.** Une image après chaque étape, avec des gros plans en pleine résolution pour les petits caractères.
- 🪟 **Utilise vos programmes.** Fenêtres Wayland et X11, menus et listes déroulantes compris.
- 📋 **Colle au lieu de taper.** Textes longs, images et fichiers arrivent en une seule étape, sans toucher à votre presse-papiers.
- 👥 **Travaille en équipe.** Plusieurs agents à la fois, chacun avec son espace de travail, son pointeur de couleur et son nom.
- ✋ **Vous laisse la priorité.** Si vous utilisez vous-même l'espace de travail d'un agent, celui-ci attend que vous ayez terminé.
- 🎯 **Vous montre les choses.** Avec un cadre, un cercle ou une flèche sur votre écran.
- 🛑 **S'arrête aussitôt.** Une touche arrête tous les agents, sans aucune configuration.
- 📍 **Apparaît dans votre barre.** Une icône indique qui travaille, et où. Un clic arrête tous les agents, son menu ouvre la vue en direct.
- 🎬 **Se laisse observer.** En direct dans une fenêtre (`hyprmate view`), en vidéo (`hyprmate record`) ou en image (`hyprmate shot`).

Le projet se compose d'un plugin Hyprland et d'un programme, `hyprmate`, qui est un serveur
[MCP](https://modelcontextprotocol.io) pour Claude Code et tout autre client MCP.

## Prérequis

- Hyprland **0.57.2**, exactement cette version
- Arch Linux, CachyOS ou une autre distribution avec un compilateur, Rust 1.88 ou plus récent et les
  fichiers d'en-tête d'Hyprland
- `ffmpeg`, uniquement pour `hyprmate record`

## Installation

Choisissez **une seule** des deux méthodes.

> [!IMPORTANT]
> Un plugin Hyprland est du code qui s'exécute au sein de votre
> bureau : lisez-le d'abord, ou ne l'installez que si vous faites confiance à son auteur.

### Sous forme de paquet (Arch, CachyOS)

Installe les deux parties. Le paquet n'est pas encore dans l'AUR, il faut donc le construire à partir de
ce dépôt :

```sh
sudo pacman -S --needed base-devel git
git clone https://github.com/arthurforster/Hyprmate.git hyprmate
cd hyprmate/packaging
makepkg -si
```

### Avec hyprpm

```sh
sudo pacman -S --needed base-devel git rust hyprpm
hyprpm update
hyprpm add https://github.com/arthurforster/Hyprmate
hyprpm enable hyprmate
cargo install --locked --git https://github.com/arthurforster/Hyprmate hyprmate
```

`cargo` place le programme dans `~/.cargo/bin`, qui doit figurer dans votre `PATH`.

## Configurer

Une seule commande, dans un terminal sous Hyprland :

```sh
hyprmate setup
```

Elle montre tout ce qu'elle fait :

- Hyprland charge le plugin, tout de suite et à chaque ouverture de session. Pour cela,
  `~/.config/hypr/hyprland.lua` reçoit, après une sauvegarde, une ligne qui charge le nouveau fichier
  `hyprmate.lua` placé à côté.
- Claude Code reçoit le serveur MCP, pour tous vos projets. Le Claude Code intégré à l'application de bureau
  est trouvé lui aussi.
- À la fin, elle vérifie l'installation et indique tout ce qui manque et comment y remédier.
  `hyprmate doctor` fait la même vérification à tout moment.

`hyprmate setup --dry-run` montre seulement les changements, `hyprmate setup --undo` les annule.

Tout autre client MCP : lancez `hyprmate mcp` comme serveur stdio.

## Première utilisation

Démarrez une nouvelle session Claude Code et demandez quelque chose :

> Utilise hyprmate : ouvre un éditeur de texte sur un espace de travail vide, écris un court poème et
> montre-moi le résultat.

> Sur l'espace de travail 2, regarde la fenêtre ouverte et dis-moi ce qui y est écrit.

Claude Code demande votre accord avant d'utiliser un outil, tant que vous ne l'avez pas autorisé. Pour
regarder l'agent travailler, lancez `hyprmate view` dans un terminal ou passez simplement sur l'espace de
travail.

Pour le web, donnez à chaque agent son propre profil de navigateur. Sinon, la page risque de s'ouvrir
dans le navigateur que vous êtes en train d'utiliser :

> Utilise hyprmate sur un espace de travail vide, lance
> `chromium --user-data-dir=$HOME/.local/share/hyprmate/chromium` et regarde la météo.

## Commandes

| Commande | Ce qu'elle fait |
|---|---|
| `hyprmate setup` | Charger le plugin à chaque connexion et connecter Claude Code |
| `hyprmate view 2` | Voir l'espace de travail 2 en direct dans une fenêtre, `q` la ferme |
| `hyprmate record 2 -o film.mp4` | Enregistrer l'espace de travail 2 en vidéo |
| `hyprmate shot 2` | Sauvegarder une image de l'espace de travail 2 |
| `hyprmate status` | Montrer quels agents travaillent, et où |
| `hyprmate stop`, `hyprmate resume` | Arrêter tous les agents, les laisser continuer |
| `hyprmate doctor` | Vérifier l'installation et dire comment corriger ce qui manque |
| `hyprmate mcp` | Le serveur MCP, lancé par Claude Code lui-même |

`hyprmate --help` affiche toutes les options.

## Touche d'arrêt

**Super + Maj + Échap** arrête tous les agents d'un coup et relâche tout ce qu'ils maintiennent enfoncé ; un
nouvel appui les laisse reprendre. La touche est disponible dès que le plugin est chargé, y compris sur
l'écran de verrouillage.

Si votre propre configuration utilise déjà cette combinaison, elle reste à vous et Hyprmate vous le signale.
Choisissez-en une autre avec l'option `stop_key`. Dans un terminal, il existe `hyprmate stop` et
`hyprmate resume`, et pour vos propres raccourcis `hl.plugin.hyprmate.stop()`, `resume()` et `toggle()`. Les
programmes lancés par un agent continuent de tourner.

## Icône dans la barre

Tant qu'un agent est connecté, un petit pointeur de sa couleur apparaît dans la zone de notification de
votre barre. Il devient un panneau stop rouge lorsque les agents sont arrêtés. Un clic arrête tous les
agents ou les laisse continuer ; le menu montre qui travaille sur quel espace de travail et ouvre la vue en
direct. Il n'y a rien à configurer : `hyprmate mcp` affiche lui-même l'icône, qui disparaît quand il n'y a
plus d'agent. Toute barre dotée d'une zone de notification StatusNotifierItem peut l'afficher, par exemple
Waybar et Noctalia. Un serveur lancé avec
`hyprmate mcp --no-tray` ne l'affiche pas.

<details>
<summary>Barres sans zone de notification ou affichage personnel</summary>

Pour une barre sans zone de notification ou un affichage personnel, `hyprmate status --watch --json` écrit
une ligne à chaque changement, au format d'un module personnalisé de Waybar :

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

## Options

Plugin, dans `~/.config/hypr/hyprmate.lua` ou `hyprland.lua`, ici avec les valeurs par défaut :

```lua
if hl.plugin.hyprmate then
    hl.config({ plugin = { hyprmate = {
        glide_ms    = 140,  -- temps que met un pointeur d'agent visible pour parcourir 600 px, 0 = saut
        grace_ms    = 1200, -- temps d'attente d'un agent après que vous avez utilisé son espace de travail
        show_cursor = 1,    -- dessiner les pointeurs des agents
        show_label  = 1,    -- avec leurs noms
        cursor_size = 26,
        stop_key    = "SUPER + SHIFT + Escape", -- "" = aucune touche
    } } })
end
```

`hyprmate mcp` accepte `--max-edge N` (côté le plus long des images, 1568 par défaut, 0 = taille réelle),
`--quality N` (JPEG, 80 par défaut) et `--everything` (images avec fond d'écran, barres et
notifications). Des images plus petites coûtent moins de tokens.

<details>
<summary>Si vous utilisez <code>ecosystem.enforce_permissions</code></summary>

Si vous avez activé `ecosystem.enforce_permissions`, le plugin et les images ont besoin de règles
(adaptez les chemins si vous utilisez hyprpm et cargo) et d'un redémarrage d'Hyprland :

```lua
hl.permission("/usr/lib/hyprmate/hyprmate.so", "plugin", "allow")
hl.permission("/usr/bin/hyprmate", "screencopy", "allow")
```

Avec la seconde règle, tout programme de votre utilisateur peut capturer l'écran en lançant `hyprmate`,
sans que Hyprland vous demande votre accord.

</details>

## Après une mise à jour d'Hyprland

Un plugin ne convient qu'à la version d'Hyprland pour laquelle il a été compilé. Après une mise à jour,
Hyprland refuse de charger l'ancien et le signale ; votre session n'en souffre pas, mais les agents ne
peuvent plus travailler tant que vous ne l'avez pas recompilé :

- Paquet : `git pull` dans le dossier cloné, puis `makepkg -Cfsi` dans `packaging`
- hyprpm : `hyprpm update`

Fermez ensuite votre session et reconnectez-vous. Si la nouvelle version d'Hyprland a modifié quelque
chose dont le plugin se sert, la compilation échoue jusqu'à la sortie d'une nouvelle version d'Hyprmate.

## Fonctionnement

```mermaid
flowchart LR
    You([Votre souris et votre clavier]) --> Yours[Vos fenêtres]
    Agent[Claude Code ou un autre client MCP] <-->|MCP| Driver[hyprmate mcp]
    subgraph Hyprland
        Yours
        Plugin[Plugin Hyprmate] -->|pointeur et clavier propres| Theirs[Fenêtres sur l'espace de travail de l'agent]
    end
    Driver -->|socket Unix| Plugin
    Theirs -->|images| Driver
```

Le plugin envoie les événements de pointeur et de clavier directement aux fenêtres de l'espace de travail
de l'agent, sans déplacer le pointeur ni le focus de la session. Il signale aussi le moment où les
fenêtres ont fini de se dessiner ; le programme prend ainsi l'image suivante au bon moment au lieu
d'attendre une durée fixe. Quand il ne se passe rien, rien n'est capturé. Le [protocole](../protocol.md)
entre les deux parties est documenté (en anglais).

## Comparaison avec d'autres solutions

| | Hyprmate | Outils de saisie (ydotool, wtype) | Compositeur imbriqué ou VM |
|---|---|---|---|
| Vous pouvez continuer à travailler en même temps | oui | non, ils agissent sur votre pointeur ou sur la fenêtre qui a le focus | oui |
| Utilise vos fenêtres ouvertes et vos comptes déjà connectés | oui | oui | non, les programmes sont lancés à part |
| L'agent est isolé de votre session | non | non | en partie, totalement avec une VM |
| Fonctionne avec d'autres compositeurs | non | oui | oui |
| Survit à une mise à jour d'Hyprland | non, le plugin doit être recompilé | oui | oui |
| Un bug peut faire planter votre session | oui, c'est un plugin | non | non |

## Limites

- **Presse-papiers :** chaque agent a le sien, sauf dans les programmes X11 : ce qu'il y copie remplace le
  vôtre, et il doit taper au lieu de coller.
- **Le glisser-déposer** d'une application à une autre est impossible pour les agents. Faire glisser à
  l'intérieur d'une fenêtre fonctionne.
- **Les programmes X11** se partagent un seul focus clavier. Un agent ne peut pas écrire dans l'un d'eux
  pendant que vous êtes dans une autre fenêtre X11 ; il doit attendre.
- **Le même programme pour vous et pour un agent :** si les deux fenêtres appartiennent à un même
  processus, l'agent perd les effets de survol quand vous bougez votre souris, et vous partagez peut-être un
  seul presse-papiers. Des profils de navigateur séparés évitent ce problème.
- **L'écran doit être allumé.** S'il est éteint (DPMS), il n'y a pas d'images.
- **Une session verrouillée** ne peut pas être utilisée par les agents.
- **Vitesse :** l'essentiel du temps est consacré à la réflexion du modèle d'IA, pas à Hyprmate. Le modèle
  reçoit des images isolées ; la vidéo en direct est destinée aux humains. Ce que coûte Hyprmate lui-même
  est mesuré pour le [plugin](../performance-plugin.md) et pour le [programme](../performance-driver.md)
  (en anglais).

## Sécurité

> [!WARNING]
> **Un agent agit comme si c'était vous.** Il peut lancer n'importe quel programme avec vos droits et
> accéder à tout ce à quoi vos programmes ont accès. Hyprmate n'est pas une sandbox. Pour les tâches
> auxquelles vous ne faites pas confiance, utilisez une machine virtuelle ou un compte utilisateur
> séparé.

- **Des images quittent votre ordinateur.** Les images de l'espace de travail de l'agent, les titres des
  fenêtres et le texte saisi sont envoyés à votre fournisseur d'IA. Hyprmate lui-même n'établit aucune
  connexion réseau.
- **Du texte affiché à l'écran peut tenter de donner des ordres à l'agent.** Hyprmate indique au modèle de
  le traiter comme des données, mais ce n'est pas une garantie. Soyez prudent avec les sites web et les
  e-mails, et laissez activées les demandes de confirmation de votre client MCP.
- **Le plugin s'exécute à l'intérieur d'Hyprland.** Un bug dans le plugin peut faire planter votre
  session.
- **Le socket de contrôle** n'est ouvert qu'à votre utilisateur (mode 0600). Tous les programmes de votre
  utilisateur peuvent s'en servir.

Signalez les problèmes de sécurité comme indiqué dans [SECURITY.md](../../SECURITY.md) (en anglais).

## En savoir plus

En anglais : [Protocole](../protocol.md) · [Tests](../testing.md) · [Qualité](../quality.md) ·
[Contribuer](../../CONTRIBUTING.md) · [Journal des modifications](../../CHANGELOG.md)

Licence : [MIT](../../LICENSE).
