<h1 align="center">makit</h1>

<p align="center"><b>Um terminal de alto desempenho para sessões de IA.</b></p>

<h2 align="center">Claude Code, Codex e opencode em um só terminal.</h2>

<p align="center">
  O makit é um terminal feito para sessões de programação com IA. Ele é nativo e leve.<br>
  Rode sessões lado a lado em painéis divididos e abas; todas as sessões anteriores ficam na barra lateral,<br>
  a um clique de onde você parou, e as que estão esperando por você aparecem marcadas.
</p>

[简体中文](README.zh-CN.md) | [English](README.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Español](README.es.md) | [Français](README.fr.md) | Português | [Deutsch](README.de.md) | [Site](https://makit.unitysight.com/en/)

> Esta tradução foi gerada por máquina e ainda não foi revisada por falantes nativos; correções via [Issues](https://github.com/nicholas-hoult/makit/issues) ou PRs são bem-vindas.

<p align="center">
  <a href="#license"><img alt="Licença: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg"></a>
  <img alt="Plataforma: macOS e prévia do Windows" src="https://img.shields.io/badge/platform-macOS%20%26%20Windows%20preview-lightgrey.svg">
  <img alt="Feito com Rust" src="https://img.shields.io/badge/built%20with-Rust-orange.svg">
  <img alt="Status: 0.1" src="https://img.shields.io/badge/version-0.1-green.svg">
</p>

<p align="center">
  <a href="#install">Instalação</a> ·
  <a href="#quick-start">Início rápido</a> ·
  <a href="#keyboard-shortcuts">Atalhos</a> ·
  <a href="#what-it-touches-on-your-machine">Privacidade</a> ·
  <a href="#build-from-source">Compilar a partir do código-fonte</a>
</p>

**Nativo e leve (instalador de 7,7 MB).** Vários temas internos bonitos, com suporte à importação de temas do iTerm2. Rust + GPUI, não é uma página web disfarçada. Somente local, nada é enviado. **macOS + Windows (prévia); Linux chega na 0.3.** Compatível com **Claude Code**, **Codex** e **opencode**.

⭐ **Se você achou útil, uma Star ou um Fork será muito bem-vindo.** Se algo parecer estranho ou você quiser um recurso, é só abrir uma [Issue](https://github.com/nicholas-hoult/makit/issues). PRs também são bem-vindos.

<p align="center">
  <img src="screenshots/dark.pt.jpg" alt="makit: uma lista de sessões agrupadas por tempo à esquerda, terminais divididos à direita" width="900">
</p>

> **Três coisas logo de início**
> - O macOS é a plataforma principal (um pacote universal para Intel + Apple Silicon). O Windows está em prévia; o Linux está previsto para a 0.3.
> - **Assinado e notarizado** (a partir da 0.2.7): abre com um clique duplo. As versões anteriores à 0.2.7 não são assinadas; veja "Primeira execução" abaixo.
> - Você precisa ter o Claude Code, o Codex ou o opencode já instalado na sua máquina. O makit não os substitui; ele apenas gerencia as sessões deles.

---

## Por que o makit

Uma sessão de programação com IA é uma conversa que vive dentro de uma janela de terminal. Feche a janela, renomeie a pasta, reinicie o Mac, e a conversa continua no disco, mas nada mais aponta para ela. Com vários projetos ao mesmo tempo, você não consegue saber qual janela está esperando por você, e a sessão de terça passada está "em algum lugar".

O makit muda a unidade: **a sessão é o objeto, não a janela.** Ele lê os registros de sessão que o Claude Code, o Codex e o opencode já gravam, então toda sessão aparece na lista, em qualquer terminal em que tenha sido iniciada, com seu projeto, estado e histórico, e continua listada depois que a janela some.

O Unix resolveu o mesmo problema para processos há muito tempo com o controle de jobs. Isto é a mesma ideia, para sessões de IA:

| Controle de jobs do Unix | makit |
|---|---|
| `jobs`: lista os jobs e seu estado | A lista de sessões: em execução / esperando por você / ociosa / parada / arquivada |
| `Stopped (tty input)`: travado esperando por você | **Aguardando aprovação / resposta**, com uma notificação |
| `fg %n`: traz um de volta | Retomada com um clique, no diretório original |
| Fechou o terminal, o job se foi | O registro da sessão está no disco: sobrevive à janela, a uma reinicialização, a uma pasta renomeada |

## O que ele faz

### Nunca perca uma sessão
Varre `~/.claude` e `~/.codex`, agrupa as sessões por projeto ou por estado e pesquisa em todas elas. As sessões iniciadas em qualquer terminal aparecem, inclusive as que pararam há muito tempo. Nada para migrar e nada enviado.

### Saiba quem está esperando
Um indicador de estado em cada sessão e uma notificação na área de trabalho quando alguma precisa de aprovação ou de uma resposta (Claude Code; instale o hook em Configurações). Abra dez sessões e olhe para um só lugar em vez de dez janelas.

### Continue de onde parou
Retome uma sessão no diretório de trabalho original. Se esse diretório foi apagado ou movido, o makit reconstrói o vínculo para que uma sessão do Claude Code não fique "perdida".

### Releia com o texto reajustado *(experimental, desativado por padrão)*
A saída do agente é quebrada à força na largura em que foi escrita. Ative a visualização com texto reajustável em Configurações e o histórico é diagramado de novo a partir do arquivo da sessão conforme você redimensiona a janela, enquanto a parte ao vivo continua sendo um terminal de verdade.

### Terminais divididos
Divisões em árvore que você redimensiona arrastando, para que uma única tela acompanhe várias sessões.

## Além disso

- **Leve**: Rust nativo + GPUI, não uma página web embrulhada. Instalador de 7,7 MB (arquitetura única), cerca de 15 MB o universal.
- **Rápido**: a lista de sessões fica pronta em cerca de 0,6–0,9 s com até 5.000 sessões; cada novo registro em uma conversa muito longa custa cerca de 0,04 ms (dados e método em "Desempenho" abaixo).
- **Nove idiomas**: chinês, inglês, japonês, coreano, espanhol, francês, português, alemão e árabe (por enquanto com layout da esquerda para a direita). A interface segue o idioma do sistema por padrão; troque em Configurações. Exceto chinês e inglês, os textos são traduzidos por máquina e ainda não foram revisados por falantes nativos, então correções são bem-vindas.
- **Bonito**: vários temas internos bonitos, com suporte à importação de temas do iTerm2. Eles acompanham a configuração clara / escura do sistema.
- **Multiplataforma**: macOS + Windows (prévia); Linux chega na 0.3.

<p align="center"><img src="screenshots/demo-search.pt.gif" alt="⌘K: pesquise todas as sessões e retome uma" width="720"><br><sub>⌘K: pesquise todas as sessões e retome uma</sub></p>

<p align="center"><img src="screenshots/demo-wait.gif" alt="Uma sessão passa de em execução para aguardando aprovação" width="720"><br><sub>Uma sessão passa de em execução para aguardando aprovação</sub></p>

<p align="center"><img src="screenshots/demo-switch.pt.gif" alt="Alternando entre painéis e abas" width="720"><br><sub>Alternando entre painéis e abas</sub></p>

### Capturas de tela

<table>
  <tr>
    <td><img src="screenshots/light.jpg" alt="Tema claro: GitHub Light"></td>
    <td><img src="screenshots/catppuccin.jpg" alt="Tema escuro: Catppuccin Mocha"></td>
    <td><img src="screenshots/dayfox.jpg" alt="Tema claro: Dayfox"></td>
  </tr>
  <tr>
    <td align="center">GitHub Light</td>
    <td align="center">Catppuccin Mocha</td>
    <td align="center">Dayfox</td>
  </tr>
</table>

### Desempenho

Com uma barra lateral de **1.200 sessões** (60 projetos × 20 sessões):

<p align="center">
  <img src="screenshots/stress-1200-sessions.pt.jpg" alt="Barra lateral com 1.200 sessões" width="640">
</p>

**Tamanho**

| Métrica | Medido |
|---|---|
| Instalador (`.dmg`, arquitetura única) | 7,7 MB |
| Executável (arquitetura única) | 18,9 MB |
| Instalador universal (Intel + Apple Silicon) | cerca de 15 MB |

**Inicialização e memória com muitas sessões**

"Lista de sessões pronta" é o tempo desde o início do processo até a lista de sessões ficar disponível para a barra lateral. "Frio" é a primeira execução (sem cache de varredura); "quente" é a mediana (mín.–máx.) das execuções seguintes. A memória é a memória residente 8 s após a inicialização.

| Cenário | Sessões | No disco | Frio | Quente | Memória do makit |
|---|---|---|---|---|---|
| Sessões pequenas | 24 | 1 MB | 561 ms | 616 (562–745) ms | 55 MB |
| Sessões pequenas | 600 | 3 MB | 778 ms | 594 (560–742) ms | 57 MB |
| Sessões pequenas | 1.200 | 5 MB | 736 ms | 691 (587–753) ms | 59 MB |
| Sessões pequenas | 5.000 | 20 MB | 1.049 ms | 890 (770–1.450) ms | 73 MB |
| Sessões de 2 MB | 200 | 401 MB | 1.644 ms | 703 (513–1.325) ms | 57 MB |
| Sessões de 1 MB | 1.000 | 1.004 MB | 3.258 ms | 1.519 (864–4.634) ms | 67 MB |
| 8 painéis de terminal, cada um com um shell | 24 | 1 MB | 595 ms | 724 (636–949) ms | 64 MB (80 MB com os 8 shells) |

**Uma conversa muito longa** (abrindo-a na visualização de conversa: primeira leitura completa e, depois, o custo de cada registro recém-acrescentado, 3 execuções):

| Arquivo da sessão | Itens da conversa | Primeira leitura completa | Cada novo registro depois |
|---|---|---|---|
| 5 MB | 2.774 | 24–30 ms | 0,05–0,06 ms |
| 50 MB | 27.733 | 230–236 ms | 0,04–0,05 ms |
| 200 MB | 110.931 | 0,93–0,97 s | 0,04 ms |

**Condições do teste**: Intel Core i7-1068NG7 (2,3 GHz, 4 núcleos), macOS 26.6.2, build de release, arquitetura única. A máquina não estava totalmente ociosa (uma IDE e outras ferramentas estavam em execução), daí as faixas de valores.

**Observações**:
- A primeira leitura de uma conversa longa é linear em relação ao tamanho dela. Cada atualização *posterior* tem tempo constante no caso comum (novos registros acrescentados ao final da conversa). Um rewind, ou uma resposta cujos blocos paralelos de chamadas de ferramentas se ramificam, reconstrói a visualização uma vez, o que leva cerca de 23 ms com 50 MB. Antes do #269, cada atualização percorria a conversa inteira de novo (cerca de 1,4 ms com 5 MB, cerca de 110 ms com 200 MB). Os números da primeira leitura foram medidos de novo na mesma máquina em outro momento, então não são uma comparação direta com a execução anterior.
- Os arquivos de sessão são sintéticos (registros alternados de usuário / assistente de cerca de 1,7 KB, encadeados como em uma sessão real), não conversas reais.
- "Quente" usa o cache de varredura que o makit gravou na execução anterior. Se uma execução foi interrompida antes de o cache ser gravado, a inicialização seguinte se comporta como uma a frio, e é por isso que a faixa do "quente" pode ser larga.
- Estes números vêm de uma máquina Intel. O Apple Silicon não foi testado e pode ir melhor.
- Ainda não medidos: latência de rolagem e de pesquisa com uma lista enorme, vazão com saídas de terminal muito grandes.
- Para reproduzir: `bash native/scripts/bench.sh` (usa o app empacotado por `bundle.sh`; para um único arquivo longo, use `python3 native/scripts/fake-sessions.py /tmp/mk 1 1 en 51200`, que gera uma sessão de 50 MB).

---

## Nome e história

**makit** tem dois significados: *make it* (fazer acontecer) e *make + kit* (um kit de ferramentas para colocar as coisas em prática). O slogan é **Make It Happen**.

A origem é bem concreta: é quarta-feira à tarde e você está trabalhando na funcionalidade de login. Na tela, você tem um editor, um terminal e duas ou três sessões de programação com IA: uma esperando sua aprovação, uma que acabou de terminar, uma parada desde ontem. No dia seguinte, você não lembra onde a conversa de ontem parou e precisa vasculhar dezenas de conversas atrás da que falava de "login"; ou as janelas de terminal estão espalhadas por todo lado, e a única forma de saber qual ainda está viva e qual está esperando por você é abri-las uma a uma.

As ferramentas de IA se organizam em torno de **sessões**, enquanto os desenvolvedores pensam em **tarefas**: "a funcionalidade de login está pronta?", e não "onde está a sessão número 5?". O makit começa pelo passo mais básico: reunir as sessões espalhadas em uma só interface, tornar o estado delas visível e deixar você voltar a qualquer uma com um clique.

---

<a id="install"></a>
## Instalação

### Download

O macOS tem um pacote universal; Intel e Apple Silicon compartilham o mesmo arquivo. Um zip de prévia para Windows também é anexado a cada release.

**[→ Baixe a versão mais recente em Releases](https://github.com/nicholas-hoult/makit/releases/latest)** (`makit-<version>-universal.dmg`, cerca de 15 MB; `-arm64` e `-x64` têm cerca da metade do tamanho, se você souber qual é o chip do seu Mac)

Baixe o `.dmg`, abra-o e arraste o makit para Aplicativos.

### Homebrew

```bash
brew install --cask nicholas-hoult/tap/makit
```

O Homebrew instala o mesmo app assinado e notarizado.

<a id="first-launch-unsigned-this-step-is-required"></a>
### Primeira execução

A partir da 0.2.7, o app é assinado com um Apple Developer ID e notarizado pela Apple: dê um clique duplo em `makit.app` e ele abre. Não há nada a permitir.

**As versões anteriores (antes da 0.2.7) não são assinadas.** O macOS as bloqueia na primeira execução; escolha uma das opções:

**Opção 1: permitir em Ajustes do Sistema**

1. Dê um clique duplo em `makit.app`. Você verá um aviso de "não é possível abrir"; clique em "OK"
2. Abra **Ajustes do Sistema → Privacidade e Segurança** e role para baixo; você verá "makit foi bloqueado"
3. Clique em **Abrir Mesmo Assim** e confirme mais uma vez

**Opção 2: remover o sinalizador de quarentena pela linha de comando**

Se a mensagem disser "**está danificado e não pode ser aberto**" (comum em pacotes baixados pelo navegador), execute:

```bash
xattr -dr com.apple.quarantine /Applications/makit.app
```

Depois, dê um clique duplo para abri-lo normalmente.

> Estes passos só se aplicam às versões não assinadas. Se você não se sente confortável com isso, todo o código-fonte está aqui e você mesmo pode compilá-lo (veja o final desta página).

### Pré-requisitos

O makit gerencia CLIs de IA **que você já instalou**, então você precisa de pelo menos uma delas:

- [Claude Code](https://claude.ai/code)
- [Codex](https://github.com/openai/codex)
- [opencode](https://opencode.ai)

Se nenhuma delas estiver instalada, o makit abrirá vazio.

---

<a id="quick-start"></a>
## Início rápido

1. Abra o makit; as sessões encontradas aparecem listadas à esquerda
2. `⌘K` para pesquisar um projeto ou tarefa, Enter para retomar
3. `⌘T` abre uma nova aba de terminal; você também pode simplesmente digitar `claude` ou `codex` nela
4. `⌘D` divide em esquerda/direita para você ver duas sessões na mesma tela

---

<a id="keyboard-shortcuts"></a>
## Atalhos de teclado

Os mais usados:

| Tecla | Ação |
|---|---|
| `⌘K` | Paleta de comandos: pesquisar projetos / tarefas, Enter para retomar uma sessão |
| `⌘T` | Nova aba de terminal |
| `⌘D` / `⌘⇧D` | Dividir esquerda/direita / em cima/embaixo |
| `⌘L` | Localizar na barra lateral a sessão da aba atual |
| `⌘,` | Configurações |

<details>
<summary>Todos os atalhos</summary>

**Sessões**

| Tecla | Ação |
|---|---|
| `⌘K` | Paleta de comandos: pesquisar projetos / tarefas, Enter para retomar uma sessão |
| `⌘⇧F` | Focar a caixa de pesquisa da barra lateral |
| `⌘L` | Localizar na barra lateral a sessão da aba atual |
| `⌘B` | Recolher / expandir a barra lateral |
| `⌘I` | Central de notificações |
| `⌘R` | Varrer a lista de sessões novamente |
| `⌘,` | Configurações |

**Abas**

| Tecla | Ação |
|---|---|
| `⌘T` | Nova aba de terminal |
| `⌘W` | Fechar a aba atual (junto com os processos em execução nela) |
| `⌘1` ~ `⌘9` | Ir para a N-ésima aba da divisão atual |
| `⌘[` `⌘]`, `⌘←` `⌘→` | Aba anterior / seguinte (volta ao início ao chegar no fim) |
| `⌃Tab`, `⌃⇧Tab` | Igual ao acima |

**Divisões**

| Tecla | Ação |
|---|---|
| `⌘D` | Dividir esquerda/direita |
| `⌘⇧D` | Dividir em cima/embaixo |
| `⌥⌘1` ~ `⌥⌘9` | Ir para a N-ésima divisão |
| `⌥⌘` + teclas de seta | Ir para a divisão adjacente |
| `⌥⌘↩` | Maximizar / restaurar a divisão atual |

**No terminal**

| Tecla | Ação |
|---|---|
| `⌘F` | Pesquisar no terminal atual |
| `⌘=` `⌘-` `⌘0` | Aumentar / diminuir / restaurar o tamanho da fonte |
| `⌘` + clique em um caminho | Abrir esse arquivo ou diretório (caminhos relativos são resolvidos a partir do diretório atual) |

> **Combinações que começam com `⌃` nunca são interceptadas**: `⌃C`, `⌃R`, `⌃L`, `⌃D` etc. chegam ao programa no terminal sem alteração; o makit não as captura. A única exceção é `⌃Tab`, para alternar entre abas.

A lista completa está no painel de Configurações do app.

</details>

---

## Quais CLIs de IA são compatíveis

Três, mas **os recursos de cada uma diferem**, então leia isto antes de instalar:

| | Claude Code | Codex | opencode |
|---|---|---|---|
| Varrer as sessões existentes nesta máquina | ✅ | ✅ | ✅ |
| Retomar sessões anteriores | ✅ | ✅ | ✅ |
| Iniciar novas sessões | ✅ | ✅ | ✅ |
| Estado em execução | ✅ | ✅ (enquanto um processo codex mantém a sessão aberta) | ✅ |
| Estado ocupado | ✅ | ❌ aparece como ociosa | ✅ |
| Estado aguardando você | ✅ | ❌ | ❌ |
| Notificações na área de trabalho | ✅ | ❌ | ❌ |
| Cartão de detalhes ao passar o mouse (diretório, branch, primeiro / último assunto) | ✅ | ✅ | não verificado |
| Retomar depois que o diretório de lançamento foi apagado | ✅ | N/A (o Codex não indexa as sessões por diretório) | não verificado |

**Por que a assimetria**: o Claude Code grava seu estado ao vivo em `~/.claude/sessions/<pid>.json`, que o makit lê. O Codex não tem nada equivalente, então o makit só consegue ver se um processo codex tem a sessão aberta: em execução ou ociosa, nunca ocupada nem aguardando. O opencode guarda suas sessões em um banco de dados SQLite, que o makit lê somente para leitura (por meio da biblioteca SQLite do sistema) para mostrar em execução e ocupada.

Os caminhos do Codex e do opencode foram menos testados em máquinas reais do que o do Claude Code; trate a exibição de estado deles como melhor esforço.

Outras CLIs (Gemini etc.) não são compatíveis por enquanto.

---

<a id="what-it-touches-on-your-machine"></a>
## O que ele toca na sua máquina

Um app que lê `~/.claude` — você tem o direito de saber exatamente o que ele faz. Aqui está tudo:

**Leituras**

- `~/.claude/projects/`, `~/.claude/sessions/`, `~/.codex/sessions/` e o banco de dados SQLite do opencode (somente leitura) — varre as sessões existentes para montar a lista e os estados

**Gravações**

- `~/.claude/makit/` — os dados do próprio makit: configurações, registros de arquivamento, cache de ícones, logs (`logs/`, só os últimos 7 dias são mantidos, sem conteúdo de conversas) e o socket usado na comunicação dos hooks. Apagá-lo não afeta suas sessões
- `~/.claude/projects/` — **somente quando você clica em retomar uma sessão do Claude Code cujo diretório de lançamento foi apagado / renomeado**, o makit cria aqui um link simbólico, para que o Claude Code encontre a conversa no local original; fora isso, ele não grava aqui
- `~/.claude/settings.json` — **só é gravado quando você clica no botão "Instalar hook"**. Se você não instalar o hook, o makit não altera um único caractere dele

**Vínculo local de sessões (desativado por padrão)**

- Somente depois que você ativar "Permitir que outros programas neste Mac leiam minhas sessões" nas configurações: o makit passa a escutar em `~/.makit/link.sock` (o diretório é 0700 e o socket 0600, então só o seu próprio usuário consegue se conectar). Outros programas desta máquina podem então listar suas sessões e ler as conversas, **somente leitura**; nada pode ser digitado em uma sessão por esse meio. Desativar a configuração fecha o socket e remove o arquivo imediatamente.
- Uma segunda configuração, separada, "Permitir também responder e aprovar sessões" (desativada por padrão, exige a primeira), permite que esses programas digitem uma resposta em uma sessão que está esperando por você, ou aprovem / recusem um pedido de permissão. Ela só escreve em sessões abertas em uma aba do makit, e apenas enquanto a sessão está em um prompt, nunca enquanto está trabalhando.

**Rede**

- Apenas uma requisição: na primeira vez que o ícone de uma ferramenta é exibido, ele baixa o favicon de `anthropic.com` / `openai.com`, guarda localmente e nunca mais o solicita
- Nada é enviado, não há telemetria e não há conta

**Processos**

- Nos terminais que você abre no makit, **fechar a aba encerra tudo o que há dentro dela** — inclusive processos em segundo plano que você iniciou à mão nessa aba (um servidor de desenvolvimento, por exemplo). Isso é proposital: uma aba é uma sessão, e ela não deve continuar gastando memória e tokens em segundo plano depois de fechada. Rode fora do makit os processos que você quer manter.

---

## FAQ

### Qual a diferença para um terminal ou um multiplexador?
O makit inclui terminais divididos, mas é organizado em torno de sessões, não de janelas: ele lista sessões iniciadas em qualquer lugar, guarda o histórico delas e diz qual está esperando. Use-o junto com o terminal de que você gosta.

### Quais agentes são compatíveis?
Claude Code, Codex e opencode. As sessões dos três podem ser listadas e retomadas. O estado "aguardando você" e as notificações são, por enquanto, só do Claude Code.

### Ele envia minhas sessões para algum lugar?
Não. Ele lê arquivos locais. A verificação de atualização só solicita informações de versão; nada sobre suas sessões, caminhos ou projetos é enviado.

### Ele é assinado?
Sim, a partir da 0.2.7: assinado com um Apple Developer ID e notarizado pela Apple. O certificado traz o nome legal do autor, porque é uma conta de desenvolvedor individual. As versões anteriores à 0.2.7 não são assinadas; os passos para abri-las estão em "Primeira execução".

---

## Problemas conhecidos

No momento não há problemas bloqueantes confirmados. Se você encontrar um problema, abra uma issue e inclua a versão do makit (Configurações → Sobre), a sua versão do macOS e o conteúdo de "Copiar diagnóstico".

---

## Roteiro

- [x] Varredura de sessões, retomada, exibição de estado
- [x] Terminais divididos, arrastar abas
- [x] Paleta de comandos e pesquisa
- [x] Fechar uma aba limpa por completo o processo da sessão
- [ ] Onboarding na primeira execução
- [ ] Notificações de atualização
- [x] Prévia do Windows (zip anexado a cada release)
- [ ] Linux (0.3)

---

<a id="build-from-source"></a>
## Compilar a partir do código-fonte

```bash
git clone https://github.com/nicholas-hoult/makit.git
cd makit

# Development mode (use --fast for everyday work: dependencies are optimized, your own code stays debug; the first build takes a few minutes to twenty-some minutes)
bash native/scripts/dev.sh --fast

# Package the .app (release build, signed locally)
bash native/scripts/bundle.sh
# Output is at .worktrees/.target-gpui/release/bundle/makit.app (when run in the main directory); without .worktrees it is at native/target/release/bundle/
```

Requisitos: macOS, Rust estável.

Execute os testes:

```bash
cargo test --manifest-path native/Cargo.toml   # main app
cargo test --manifest-path core/Cargo.toml     # session scanning, resume, and other core logic
```

---

## Stack tecnológica

Rust puro: a interface é o [GPUI](https://www.gpui.rs/) (o framework de UI do Zed) e o núcleo do terminal é o [alacritty_terminal](https://github.com/alacritty/alacritty). O resultado da compilação é um `.app` autocontido; Node e Rust não são necessários depois da instalação.

---

## Contribuindo

- ⭐ Se você achou útil, dê uma **Star**; se quiser mudar algo, faça um **Fork** e mexa à vontade
- Se você esbarrar em um problema ou quiser um novo recurso, abra uma [Issue](https://github.com/nicholas-hoult/makit/issues) (o template lembra você de anexar a versão e o diagnóstico)
- Se você quer que suas alterações sejam incorporadas, é só abrir um PR; para mudanças maiores, abra antes uma Issue para discutir

---

<a id="license"></a>
## Licença

Licenciado em dupla licença, à sua escolha:

- [MIT](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)

A menos que você declare explicitamente o contrário, qualquer contribuição que você enviar a este projeto é publicada sob a dupla licença acima, sem termos adicionais.

Licenças de terceiros: [dependências Rust](THIRD_PARTY_LICENSES.md), [temas de cores internos](THIRD_PARTY_THEMES.md).

## Agradecimentos

- [GPUI](https://www.gpui.rs/), [alacritty_terminal](https://github.com/alacritty/alacritty) — a base deste app
- [Claude Code](https://claude.ai/code) — o jeito de trabalhar que ele trouxe veio primeiro, e só depois surgiu a necessidade de gerenciar esse jeito de trabalhar
