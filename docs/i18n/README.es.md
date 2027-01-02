<div align="center">

<img src="../assets/logo.svg" width="112" alt="">

# Hyprmate

**Agentes de IA con su propio ratón y teclado en tu sesión de [Hyprland](https://hypr.land).<br>Los tuyos quedan libres.**

[![CI](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml)
[![Hyprland 0.57.2](https://img.shields.io/badge/Hyprland-0.57.2-89b4fa)](#requisitos)
[![MCP](https://img.shields.io/badge/MCP-server-ff7a45)](https://modelcontextprotocol.io)
[![MIT](https://img.shields.io/badge/license-MIT-3ecf8e)](../../LICENSE)

[English](../../README.md) · [Deutsch](README.de.md) · **Español** · [Français](README.fr.md) ·
[Português](README.pt-BR.md) · [Русский](README.ru.md) · [简体中文](README.zh-CN.md) ·
[日本語](README.ja.md)

<img src="../assets/demo.webp" width="860" alt="Escribes código mientras un agente rellena un formulario en otro workspace, mostrado en vivo en una ventana pequeña">

Escribes código mientras un agente planea un viaje en el workspace 2, mostrado en vivo con `hyprmate view`.<br>Filmado imagen por imagen en una máquina virtual, así que la velocidad no es la real.

[Instalación](#instalación) · [Primeros pasos](#primeros-pasos) · [Comandos](#comandos) · [Opciones](#opciones) · [Cómo funciona](#cómo-funciona) · [Seguridad](#seguridad)

</div>

Hyprmate da a los agentes de IA su propio ratón, su propio teclado y una imagen en vivo dentro de tu sesión
de [Hyprland](https://hypr.land) en marcha, cada uno en su propio workspace. Tu ratón, tu teclado y tu foco
siguen siendo tuyos: tú sigues trabajando mientras un agente hace clic y escribe en otro sitio.

*Esto es una traducción. La versión de referencia es la inglesa.*

> [!NOTE]
> Estado: versión temprana para Hyprland 0.57.2. Hasta ahora se ha probado en una máquina virtual
> y en un ordenador con gráficos AMD ([informe](../reports/hardware-radeon-780m-rx7600m.md)). Se agradecen
> otros [informes](../hardware.md).

## Qué puede hacer

- 🖱️ **Trabaja en segundo plano.** Hace clic, arrastra, se desplaza y escribe en un workspace que no tiene por qué estar visible.
- 👀 **Ve lo que hace.** Una captura después de cada paso, con recortes a resolución completa para el texto pequeño.
- 🪟 **Usa tus programas.** Ventanas de Wayland y de X11, incluidos los menús y las listas desplegables.
- 📋 **Pega en lugar de teclear.** Los textos largos, las imágenes y los archivos llegan en un solo paso, sin tocar tu portapapeles.
- 👥 **Trabaja en equipo.** Varios agentes a la vez, cada uno con su workspace, su puntero de color y su nombre.
- ✋ **Te cede el paso.** Si usas tú el workspace de un agente, este espera a que termines.
- 🎯 **Te señala cosas.** Con un recuadro, un círculo o una flecha en tu pantalla.
- 🛑 **Se detiene al instante.** Una tecla detiene a todos los agentes, sin configurar nada.
- 📍 **Aparece en tu barra.** Un icono indica quién trabaja y dónde. Un clic detiene a todos los agentes y su menú abre la vista en vivo.
- 🎬 **Se puede observar.** En vivo en una ventana (`hyprmate view`), en vídeo (`hyprmate record`) o en una captura (`hyprmate shot`).

Consta de un plugin de Hyprland y un programa, `hyprmate`, que es un servidor
[MCP](https://modelcontextprotocol.io) para Claude Code y cualquier otro cliente MCP.

## Requisitos

- Hyprland **0.57.2**, exactamente esta versión
- Arch Linux, CachyOS u otra distribución con un compilador, Rust 1.88 o posterior y las cabeceras de
  Hyprland
- `ffmpeg`, solo para `hyprmate record`

## Instalación

Elige **una** de las dos formas.

> [!IMPORTANT]
> Un plugin de Hyprland es código que se ejecuta dentro de tu escritorio, así
> que antes léelo o asegúrate de que confías en su autor.

### Como paquete (Arch, CachyOS)

Instala las dos partes. El paquete todavía no está en el AUR, así que compílalo desde este repositorio:

```sh
sudo pacman -S --needed base-devel git
git clone https://github.com/arthurforster/Hyprmate.git hyprmate
cd hyprmate/packaging
makepkg -si
```

### Con hyprpm

```sh
sudo pacman -S --needed base-devel git rust hyprpm
hyprpm update
hyprpm add https://github.com/arthurforster/Hyprmate
hyprpm enable hyprmate
cargo install --locked --git https://github.com/arthurforster/Hyprmate hyprmate
```

`cargo` deja el programa en `~/.cargo/bin`, que tiene que estar en tu `PATH`.

## Configurarlo

Un solo comando, en una terminal dentro de Hyprland:

```sh
hyprmate setup
```

Muestra todo lo que hace:

- Hyprland carga el plugin, ahora y cada vez que inicias sesión. Para ello `~/.config/hypr/hyprland.lua`
  recibe, tras una copia de seguridad, una línea que carga el nuevo archivo `hyprmate.lua` situado al lado.
- Claude Code recibe el servidor MCP, para todos tus proyectos. También encuentra el Claude Code incluido
  en la aplicación de escritorio.
- Al final comprueba la instalación e indica todo lo que falta y cómo solucionarlo. `hyprmate doctor` hace
  la misma comprobación en cualquier momento.

`hyprmate setup --dry-run` solo muestra los cambios, `hyprmate setup --undo` los deshace.

Cualquier otro cliente MCP: inicia `hyprmate mcp` como servidor stdio.

## Primeros pasos

Abre una sesión nueva de Claude Code y pídele algo:

> Usa hyprmate: abre un editor de texto en un workspace vacío, escribe un poema corto y enséñame el
> resultado.

> En el workspace 2, mira la ventana que está abierta y dime qué pone.

Claude Code pregunta antes de usar una herramienta hasta que le des permiso. Para ver lo que hace,
ejecuta `hyprmate view` en una terminal o simplemente cambia a ese workspace.

Para la web, haz que cada agente use su propio perfil de navegador. Si no, la página puede abrirse en el
navegador que estás usando tú:

> Usa hyprmate en un workspace vacío, inicia
> `chromium --user-data-dir=$HOME/.local/share/hyprmate/chromium` y mira qué tiempo va a hacer.

## Comandos

| Comando | Qué hace |
|---|---|
| `hyprmate setup` | Cargar el plugin en cada inicio de sesión y conectar Claude Code |
| `hyprmate view 2` | Ver el workspace 2 en vivo en una ventana, `q` la cierra |
| `hyprmate record 2 -o film.mp4` | Grabar el workspace 2 en vídeo |
| `hyprmate shot 2` | Guardar una captura del workspace 2 |
| `hyprmate status` | Mostrar qué agentes trabajan y dónde |
| `hyprmate stop`, `hyprmate resume` | Detener a todos los agentes, dejarlos continuar |
| `hyprmate doctor` | Comprobar la instalación y decir cómo arreglar lo que falte |
| `hyprmate mcp` | El servidor MCP, lo inicia el propio Claude Code |

`hyprmate --help` muestra todas las opciones.

## Tecla de parada

**Super + Mayús + Escape** detiene a todos los agentes a la vez y suelta todo lo que tengan pulsado; si la
pulsas otra vez, pueden continuar. La tecla está disponible en cuanto se carga el plugin, también en la
pantalla de bloqueo.

Si tu propia configuración ya usa esta combinación, sigue siendo tuya y Hyprmate te avisa. Elige otra con la
opción `stop_key`. En la terminal existen `hyprmate stop` y `hyprmate resume`, y para tus propios atajos
`hl.plugin.hyprmate.stop()`, `resume()` y `toggle()`. Los programas que haya iniciado un agente siguen en
ejecución.

## Icono en la barra

Mientras haya un agente conectado, en la bandeja de tu barra aparece un pequeño puntero de su color. Cuando
los agentes están detenidos, se convierte en una señal de stop roja. Un clic detiene a todos los agentes o
les permite continuar; el menú muestra quién trabaja en qué workspace y abre la vista en directo.
No hay nada que configurar: `hyprmate mcp` muestra el icono por sí mismo y, sin agentes, desaparece. Puede
mostrarlo cualquier barra con una bandeja para StatusNotifierItem, por ejemplo Waybar y Noctalia.
Un servidor iniciado con
`hyprmate mcp --no-tray` no lo muestra.

<details>
<summary>Barras sin bandeja o un indicador propio</summary>

Para una barra sin bandeja o un indicador propio, `hyprmate status --watch --json` escribe una línea con
cada cambio, en el formato de un módulo personalizado de Waybar:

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

## Opciones

Plugin, en `~/.config/hypr/hyprmate.lua` o `hyprland.lua`, aquí con los valores predeterminados:

```lua
if hl.plugin.hyprmate then
    hl.config({ plugin = { hyprmate = {
        glide_ms    = 140,  -- cuánto tarda un puntero de agente visible en recorrer 600 px, 0 = salta
        grace_ms    = 1200, -- cuánto espera un agente después de que uses su workspace
        show_cursor = 1,    -- dibujar los punteros de los agentes
        show_label  = 1,    -- con sus nombres
        cursor_size = 26,
        stop_key    = "SUPER + SHIFT + Escape", -- "" = sin tecla
    } } })
end
```

`hyprmate mcp` admite `--max-edge N` (lado más largo de las capturas, 1568 por defecto, 0 = tamaño completo),
`--quality N` (JPEG, 80 por defecto) y `--everything` (capturas con fondo de pantalla, barras y
notificaciones). Las capturas más pequeñas gastan menos tokens.

<details>
<summary>Si usas <code>ecosystem.enforce_permissions</code></summary>

Si tienes activado `ecosystem.enforce_permissions`, el plugin y las capturas necesitan reglas (adapta las
rutas si usas hyprpm y cargo), y hay que reiniciar Hyprland:

```lua
hl.permission("/usr/lib/hyprmate/hyprmate.so", "plugin", "allow")
hl.permission("/usr/bin/hyprmate", "screencopy", "allow")
```

Con la segunda regla, cualquier programa de tu usuario puede hacer capturas de la pantalla iniciando
`hyprmate`, sin que Hyprland te pregunte.

</details>

## Después de actualizar Hyprland

Un plugin solo sirve para la versión de Hyprland para la que se compiló. Tras una actualización, Hyprland se
niega a cargar el antiguo y te avisa. A tu sesión no le pasa nada, pero los agentes no pueden trabajar hasta
que lo recompiles:

- Paquete: `git pull` en la carpeta clonada y después `makepkg -Cfsi` en `packaging`
- hyprpm: `hyprpm update`

Después cierra sesión y vuelve a entrar. Si el nuevo Hyprland ha cambiado algo que usa el plugin, la
compilación falla hasta que haya una nueva versión de Hyprmate.

## Cómo funciona

```mermaid
flowchart LR
    You([Tu ratón y tu teclado]) --> Yours[Tus ventanas]
    Agent[Claude Code u otro cliente MCP] <-->|MCP| Driver[hyprmate mcp]
    subgraph Hyprland
        Yours
        Plugin[Plugin Hyprmate] -->|puntero y teclado propios| Theirs[Ventanas en el workspace del agente]
    end
    Driver -->|Socket Unix| Plugin
    Theirs -->|capturas| Driver
```

El plugin envía los eventos de puntero y teclado directamente a las ventanas del workspace del agente, sin
mover el puntero ni el foco de la sesión. También avisa cuando las ventanas han terminado de dibujarse, así
que el programa hace la siguiente captura en el momento justo en vez de esperar un tiempo fijo. Cuando no
pasa nada, no se captura nada. El [protocolo](../protocol.md) entre las dos partes está documentado (en
inglés).

## Comparación con otras opciones

| | Hyprmate | Herramientas de entrada (ydotool, wtype) | Compositor anidado o VM |
|---|---|---|---|
| Puedes seguir trabajando mientras tanto | sí | no, actúan sobre tu puntero o sobre la ventana que tiene el foco | sí |
| Usa tus ventanas abiertas y tus sesiones iniciadas | sí | sí | no, los programas se inician aparte |
| El agente está aislado de tu sesión | no | no | en parte; en una VM, por completo |
| Funciona con otros compositores | no | sí | sí |
| Sobrevive a una actualización de Hyprland | no, hay que recompilar el plugin | sí | sí |
| Un fallo puede tumbar tu sesión | sí, es un plugin | no | no |

## Limitaciones

- **Portapapeles:** cada agente tiene el suyo, salvo en los programas X11: lo que copia ahí sustituye al
  tuyo, y tiene que teclear en lugar de pegar.
- **Arrastrar y soltar** de una aplicación a otra no es posible para los agentes. Arrastrar dentro de una
  ventana sí funciona.
- **Los programas X11** comparten un único foco de teclado. Un agente no puede escribir en uno mientras tú
  estás en otra ventana X11; tiene que esperar.
- **El mismo programa para ti y para un agente:** si las dos ventanas pertenecen al mismo proceso, el agente
  pierde los efectos hover cuando mueves el ratón, y puede que compartáis un solo portapapeles. Con perfiles
  de navegador separados se evita.
- **El monitor tiene que estar encendido.** Si está apagado (DPMS), no hay capturas.
- **Una sesión bloqueada** no la pueden usar los agentes.
- **Velocidad:** la mayor parte del tiempo se va en lo que piensa el modelo de IA, no en Hyprmate. El modelo
  recibe capturas sueltas; el vídeo en vivo es para las personas. Lo que cuesta Hyprmate en sí está medido
  para el [plugin](../performance-plugin.md) y el [programa](../performance-driver.md) (en inglés).

## Seguridad

> [!WARNING]
> **Un agente actúa como si fueras tú.** Puede iniciar cualquier programa con tus permisos y llegar a todo lo
> que alcanzan tus programas. Hyprmate no es un sandbox. Para tareas de las que no te fíes, usa una máquina
> virtual o un usuario aparte.

- **Las capturas salen de tu equipo.** Las capturas del workspace del agente, los títulos de las ventanas y
  el texto escrito van a tu proveedor de IA. Hyprmate en sí no hace ninguna conexión de red.
- **El texto en pantalla puede intentar darle órdenes al agente.** Hyprmate le indica al modelo que lo trate
  como datos, pero eso no es ninguna garantía. Ten cuidado con las webs y el correo, y mantén activadas las
  confirmaciones de tu cliente MCP.
- **El plugin se ejecuta dentro de Hyprland.** Un fallo en él puede tumbar tu sesión.
- **El socket de control** solo está abierto para tu usuario (modo 0600). Cualquier programa de tu usuario
  puede usarlo.

Informa de los problemas de seguridad como se describe en [SECURITY.md](../../SECURITY.md) (en inglés).

## Más

En inglés: [Protocolo](../protocol.md) · [Pruebas](../testing.md) · [Calidad](../quality.md) ·
[Contribuir](../../CONTRIBUTING.md) · [Registro de cambios](../../CHANGELOG.md)

Licencia: [MIT](../../LICENSE).
