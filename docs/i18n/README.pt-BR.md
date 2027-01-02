<div align="center">

<img src="../assets/logo.svg" width="112" alt="">

# Hyprmate

**Agentes de IA com mouse e teclado próprios na sua sessão do [Hyprland](https://hypr.land).<br>Os seus continuam livres.**

[![CI](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml)
[![Hyprland 0.57.2](https://img.shields.io/badge/Hyprland-0.57.2-89b4fa)](#requisitos)
[![MCP](https://img.shields.io/badge/MCP-server-ff7a45)](https://modelcontextprotocol.io)
[![MIT](https://img.shields.io/badge/license-MIT-3ecf8e)](../../LICENSE)

[English](../../README.md) · [Deutsch](README.de.md) · [Español](README.es.md) · [Français](README.fr.md) ·
**Português** · [Русский](README.ru.md) · [简体中文](README.zh-CN.md) ·
[日本語](README.ja.md)

<img src="../assets/demo.webp" width="860" alt="Você escreve código enquanto um agente preenche um formulário em outro workspace, mostrado ao vivo em uma janela pequena">

Você escreve código enquanto um agente planeja uma viagem no workspace 2, mostrado ao vivo com `hyprmate view`.<br>Filmado quadro a quadro em uma máquina virtual, então a velocidade não é a real.

[Instalação](#instalação) · [Primeiros passos](#primeiros-passos) · [Comandos](#comandos) · [Opções](#opções) · [Como funciona](#como-funciona) · [Segurança](#segurança)

</div>

O Hyprmate dá aos agentes de IA um mouse próprio, um teclado próprio e uma imagem ao vivo dentro da sua
sessão do [Hyprland](https://hypr.land) em execução, cada um no seu próprio workspace. Seu mouse, seu
teclado e seu foco continuam sendo seus: você segue trabalhando enquanto um agente clica e digita em outro
lugar.

*Esta é uma tradução. A versão de referência é a inglesa.*

> [!NOTE]
> Status: versão inicial para o Hyprland 0.57.2. Até agora foi testado em uma máquina virtual e em um
> computador com gráficos AMD ([relatório](../reports/hardware-radeon-780m-rx7600m.md)). Outros
> [relatórios](../hardware.md) são bem-vindos.

## O que ele pode fazer

- 🖱️ **Trabalha em segundo plano.** Clica, arrasta, rola e digita em um workspace que não precisa estar visível.
- 👀 **Vê o que faz.** Uma captura depois de cada passo, com recortes em resolução total para textos pequenos.
- 🪟 **Usa seus programas.** Janelas Wayland e X11, incluindo menus e listas suspensas.
- 📋 **Cola em vez de digitar.** Textos longos, imagens e arquivos chegam em um único passo, sem mexer na sua área de transferência.
- 👥 **Trabalha em equipe.** Vários agentes ao mesmo tempo, cada um com seu workspace, seu ponteiro colorido e seu nome.
- ✋ **Dá a vez a você.** Se você mesmo usar o workspace de um agente, ele espera até você terminar.
- 🎯 **Mostra as coisas a você.** Com um retângulo, um círculo ou uma seta na sua tela.
- 🛑 **Para na hora.** Uma tecla interrompe todos os agentes, sem configurar nada.
- 📍 **Aparece na sua barra.** Um ícone mostra quem trabalha e onde. Um clique interrompe todos os agentes, e o menu abre a visualização ao vivo.
- 🎬 **Pode ser observado.** Ao vivo em uma janela (`hyprmate view`), em vídeo (`hyprmate record`) ou em uma captura (`hyprmate shot`).

Ele é formado por um plugin do Hyprland e um programa, o `hyprmate`, que é um servidor
[MCP](https://modelcontextprotocol.io) para o Claude Code e qualquer outro cliente MCP.

## Requisitos

- Hyprland **0.57.2**, exatamente esta versão
- Arch Linux, CachyOS ou outra distribuição com um compilador, Rust 1.88 ou mais recente e os headers do
  Hyprland
- `ffmpeg`, só para o `hyprmate record`

## Instalação

Escolha **um** dos dois caminhos.

> [!IMPORTANT]
> Um plugin do Hyprland é código que roda dentro do seu desktop, então antes
> leia o código ou tenha certeza de que confia no autor.

### Como pacote (Arch, CachyOS)

Instala as duas partes. O pacote ainda não está no AUR, então compile a partir deste repositório:

```sh
sudo pacman -S --needed base-devel git
git clone https://github.com/arthurforster/Hyprmate.git hyprmate
cd hyprmate/packaging
makepkg -si
```

### Com o hyprpm

```sh
sudo pacman -S --needed base-devel git rust hyprpm
hyprpm update
hyprpm add https://github.com/arthurforster/Hyprmate
hyprpm enable hyprmate
cargo install --locked --git https://github.com/arthurforster/Hyprmate hyprmate
```

O `cargo` coloca o programa em `~/.cargo/bin`, que precisa estar no seu `PATH`.

## Configurar

Um único comando, em um terminal dentro do Hyprland:

```sh
hyprmate setup
```

Ele mostra tudo o que faz:

- O Hyprland carrega o plugin, agora e a cada login. Para isso, `~/.config/hypr/hyprland.lua` recebe, depois
  de um backup, uma linha que carrega o novo arquivo `hyprmate.lua` ao lado dele.
- O Claude Code recebe o servidor MCP, para todos os seus projetos. O Claude Code que vem no aplicativo de
  desktop também é encontrado.
- No fim, ele verifica a instalação e indica tudo o que falta e como resolver. `hyprmate doctor` faz a mesma
  verificação a qualquer momento.

`hyprmate setup --dry-run` apenas mostra as mudanças, `hyprmate setup --undo` as desfaz.

Qualquer outro cliente MCP: inicie `hyprmate mcp` como servidor stdio.

## Primeiros passos

Abra uma nova sessão do Claude Code e peça alguma coisa:

> Use o hyprmate: abra um editor de texto em um workspace vazio, escreva um poema curto e me mostre o
> resultado.

> No workspace 2, olhe a janela aberta e me diga o que está escrito nela.

O Claude Code pergunta antes de usar uma ferramenta até você permitir. Para acompanhar, rode `hyprmate view`
em um terminal ou simplesmente mude para o workspace.

Para a web, faça cada agente usar um perfil de navegador próprio. Caso contrário, a página pode abrir no
navegador que você está usando:

> Use o hyprmate em um workspace vazio, inicie
> `chromium --user-data-dir=$HOME/.local/share/hyprmate/chromium` e veja a previsão do tempo.

## Comandos

| Comando | O que faz |
|---|---|
| `hyprmate setup` | Carregar o plugin a cada login e conectar o Claude Code |
| `hyprmate view 2` | Ver o workspace 2 ao vivo em uma janela, `q` fecha |
| `hyprmate record 2 -o film.mp4` | Gravar o workspace 2 em vídeo |
| `hyprmate shot 2` | Salvar uma captura do workspace 2 |
| `hyprmate status` | Mostrar quais agentes estão trabalhando e onde |
| `hyprmate stop`, `hyprmate resume` | Parar todos os agentes, deixá-los continuar |
| `hyprmate doctor` | Verificar a instalação e dizer como corrigir o que falta |
| `hyprmate mcp` | O servidor MCP, iniciado pelo próprio Claude Code |

`hyprmate --help` lista todas as opções.

## Tecla de parada

**Super + Shift + Escape** interrompe todos os agentes de uma vez e solta tudo o que eles estiverem
segurando; ao pressioná-la de novo, eles podem continuar. A tecla existe assim que o plugin é carregado,
também na tela de bloqueio.

Se a sua própria configuração já usa essa combinação, ela continua sendo sua e o Hyprmate avisa. Escolha
outra com a opção `stop_key`. No terminal existem `hyprmate stop` e `hyprmate resume` e, para os seus
próprios atalhos, `hl.plugin.hyprmate.stop()`, `resume()` e `toggle()`. Os programas que um agente iniciou
continuam rodando.

## Ícone na barra

Enquanto houver um agente conectado, um pequeno ponteiro na cor dele aparece na bandeja da sua barra. Quando
os agentes estão parados, ele vira uma placa de pare vermelha. Um clique interrompe todos os agentes ou permite
que continuem; o menu mostra quem trabalha em qual workspace e abre a visualização ao vivo. Não há
nada para configurar: o próprio `hyprmate mcp` mostra o ícone e, sem agentes, ele desaparece. Qualquer barra
com bandeja para StatusNotifierItem pode mostrá-lo, por exemplo Waybar e Noctalia.
Um servidor iniciado com
`hyprmate mcp --no-tray` não o mostra.

<details>
<summary>Barras sem bandeja ou um indicador próprio</summary>

Para uma barra sem bandeja ou um indicador próprio, `hyprmate status --watch --json` escreve uma linha a
cada mudança, no formato de um módulo personalizado do Waybar:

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

## Opções

Plugin, em `~/.config/hypr/hyprmate.lua` ou `hyprland.lua`, aqui com os valores padrão:

```lua
if hl.plugin.hyprmate then
    hl.config({ plugin = { hyprmate = {
        glide_ms    = 140,  -- quanto tempo um ponteiro de agente visível leva para deslizar 600 px, 0 = pula
        grace_ms    = 1200, -- quanto tempo um agente espera depois que você usou o workspace dele
        show_cursor = 1,    -- desenhar os ponteiros dos agentes
        show_label  = 1,    -- com os nomes deles
        cursor_size = 26,
        stop_key    = "SUPER + SHIFT + Escape", -- "" = nenhuma tecla
    } } })
end
```

O `hyprmate mcp` aceita `--max-edge N` (lado maior das capturas, padrão 1568, 0 = tamanho total),
`--quality N` (JPEG, padrão 80) e `--everything` (capturas com papel de parede, barras e notificações).
Capturas menores gastam menos tokens.

<details>
<summary>Se você usa <code>ecosystem.enforce_permissions</code></summary>

Se você ativou `ecosystem.enforce_permissions`, o plugin e as capturas precisam de regras (ajuste os caminhos
se usar hyprpm e cargo), e é preciso reiniciar o Hyprland:

```lua
hl.permission("/usr/lib/hyprmate/hyprmate.so", "plugin", "allow")
hl.permission("/usr/bin/hyprmate", "screencopy", "allow")
```

Com a segunda regra, qualquer programa do seu usuário pode capturar a tela iniciando o `hyprmate`, sem
que o Hyprland pergunte a você.

</details>

## Depois de uma atualização do Hyprland

Um plugin só serve para a versão do Hyprland para a qual foi compilado. Depois de uma atualização, o Hyprland
se recusa a carregar o antigo e avisa. Sua sessão não é afetada, mas os agentes não conseguem trabalhar até
você recompilar o plugin:

- Pacote: `git pull` na pasta clonada e depois `makepkg -Cfsi` em `packaging`
- hyprpm: `hyprpm update`

Depois encerre a sessão e entre de novo. Se o novo Hyprland mudou algo que o plugin usa, a compilação falha
até sair uma nova versão do Hyprmate.

## Como funciona

```mermaid
flowchart LR
    You([Seu mouse e seu teclado]) --> Yours[Suas janelas]
    Agent[Claude Code ou outro cliente MCP] <-->|MCP| Driver[hyprmate mcp]
    subgraph Hyprland
        Yours
        Plugin[Plugin Hyprmate] -->|ponteiro e teclado próprios| Theirs[Janelas no workspace do agente]
    end
    Driver -->|Socket Unix| Plugin
    Theirs -->|capturas| Driver
```

O plugin envia os eventos de ponteiro e teclado diretamente às janelas do workspace do agente, sem mover o
ponteiro nem o foco da sessão. Ele também avisa quando as janelas terminaram de desenhar, e assim o programa
faz a próxima captura no momento certo em vez de esperar um tempo fixo. Quando nada acontece, nada é
capturado. O [protocolo](../protocol.md) entre as duas partes está documentado (em inglês).

## Comparação com outras opções

| | Hyprmate | Ferramentas de entrada (ydotool, wtype) | Compositor aninhado ou VM |
|---|---|---|---|
| Você pode continuar trabalhando enquanto isso | sim | não, elas agem no seu ponteiro ou na janela em foco | sim |
| Usa suas janelas abertas e seus logins | sim | sim | não, os programas são iniciados à parte |
| O agente fica isolado da sua sessão | não | não | em parte; em uma VM, totalmente |
| Funciona com outros compositores | não | sim | sim |
| Sobrevive a uma atualização do Hyprland | não, é preciso recompilar o plugin | sim | sim |
| Um bug pode derrubar sua sessão | sim, é um plugin | não | não |

## Limitações

- **Área de transferência:** cada agente tem a sua, exceto em programas X11: o que ele copia ali substitui a
  sua, e ele precisa digitar em vez de colar.
- **Arrastar e soltar** de um aplicativo para outro não é possível para os agentes. Arrastar dentro de uma
  janela funciona.
- **Programas X11** compartilham um único foco de teclado. Um agente não consegue digitar em um deles
  enquanto você está em outra janela X11; ele tem que esperar.
- **O mesmo programa para você e um agente:** se as duas janelas pertencem ao mesmo processo, o agente perde
  os efeitos de hover quando você move o mouse, e vocês podem acabar dividindo uma única área de
  transferência. Perfis de navegador separados evitam isso.
- **O monitor precisa estar ligado.** Se estiver desligado (DPMS), não há capturas.
- **Uma sessão bloqueada** não pode ser usada pelos agentes.
- **Velocidade:** a maior parte do tempo vai para o raciocínio do modelo de IA, não para o Hyprmate. O modelo
  recebe capturas avulsas; o vídeo ao vivo é para as pessoas. O custo do Hyprmate em si está medido para o
  [plugin](../performance-plugin.md) e o [programa](../performance-driver.md) (em inglês).

## Segurança

> [!WARNING]
> **Um agente age como se fosse você.** Ele pode iniciar qualquer programa com as suas permissões e acessar
> tudo o que os seus programas conseguem acessar. O Hyprmate não é um sandbox. Para tarefas em que você não
> confia, use uma máquina virtual ou um usuário separado.

- **As capturas saem do seu computador.** Capturas do workspace do agente, títulos de janelas e o texto
  digitado vão para o seu provedor de IA. O Hyprmate em si não faz nenhuma conexão de rede.
- **O texto na tela pode tentar dar ordens ao agente.** O Hyprmate diz ao modelo para tratá-lo como dados,
  mas isso não é garantia. Tenha cuidado com sites e e-mails e mantenha ativadas as confirmações do seu
  cliente MCP.
- **O plugin roda dentro do Hyprland.** Um bug nele pode derrubar sua sessão.
- **O socket de controle** só está aberto para o seu usuário (modo 0600). Qualquer programa do seu usuário
  pode usá-lo.

Relate problemas de segurança conforme descrito em [SECURITY.md](../../SECURITY.md) (em inglês).

## Mais

Em inglês: [Protocolo](../protocol.md) · [Testes](../testing.md) · [Qualidade](../quality.md) ·
[Contribuir](../../CONTRIBUTING.md) · [Histórico de mudanças](../../CHANGELOG.md)

Licença: [MIT](../../LICENSE).
