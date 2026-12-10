<h1 align="center">makit</h1>

<p align="center"><b>Un terminal de alto rendimiento para sesiones de IA.</b></p>

<h2 align="center">Claude Code, Codex y opencode en un solo terminal.</h2>

<p align="center">
  makit es un terminal creado para sesiones de programación con IA. Es nativo y ligero.<br>
  Ejecuta sesiones en paralelo con paneles divididos y pestañas; todas las sesiones anteriores están en la barra lateral,<br>
  a un clic del punto donde las dejaste, y las que te están esperando aparecen marcadas.
</p>

[简体中文](README.zh-CN.md) | [English](README.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | Español | [Français](README.fr.md) | [Português](README.pt-BR.md) | [Deutsch](README.de.md) | [Sitio web](https://makit.unitysight.com/en/)

> Esta traducción ha sido generada automáticamente y aún no ha sido revisada por hablantes nativos; las correcciones son bienvenidas mediante [Issues](https://github.com/nicholas-hoult/makit/issues) o PRs.

<p align="center">
  <a href="#license"><img alt="Licencia: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg"></a>
  <img alt="Plataforma: macOS y versión preliminar de Windows" src="https://img.shields.io/badge/platform-macOS%20%26%20Windows%20preview-lightgrey.svg">
  <img alt="Hecho con Rust" src="https://img.shields.io/badge/built%20with-Rust-orange.svg">
  <img alt="Estado: 0.1" src="https://img.shields.io/badge/version-0.1-green.svg">
</p>

<p align="center">
  <a href="#install">Instalación</a> ·
  <a href="#quick-start">Inicio rápido</a> ·
  <a href="#keyboard-shortcuts">Atajos</a> ·
  <a href="#what-it-touches-on-your-machine">Privacidad</a> ·
  <a href="#build-from-source">Compilar desde el código fuente</a>
</p>

**Nativo y ligero (instalador de 7.7 MB).** Varios temas integrados muy cuidados, con compatibilidad para importar temas de iTerm2. Rust + GPUI, no una página web disfrazada. Solo local, no se sube nada. **macOS + Windows (versión preliminar); Linux llegará en la 0.3.** Compatible con **Claude Code**, **Codex** y **opencode**.

⭐ **Si te resulta útil, una Star o un Fork serán muy bienvenidos.** Si algo no te convence o echas en falta una función, abre un [Issue](https://github.com/nicholas-hoult/makit/issues). Los PRs también son bienvenidos.

<p align="center">
  <img src="screenshots/dark.es.jpg" alt="makit: a la izquierda, una lista de sesiones agrupadas por tiempo; a la derecha, terminales divididos" width="900">
</p>

> **Tres cosas por adelantado**
> - macOS es la compilación principal (un paquete universal para Intel + Apple Silicon). Windows es una versión preliminar; Linux está previsto para la 0.3.
> - **Firmado y notarizado** (desde la 0.2.7): se abre con un doble clic. Las versiones anteriores a la 0.2.7 no están firmadas; consulta «Primer inicio» más abajo.
> - Necesitas tener ya instalado Claude Code, Codex u opencode en tu equipo. makit no los reemplaza; solo gestiona sus sesiones.

---

## Por qué makit

Una sesión de programación con IA es una conversación que vive en una ventana de terminal. Cierras la ventana, renombras la carpeta, reinicias el Mac, y la conversación sigue en el disco, pero ya nada apunta a ella. Con varios proyectos en marcha a la vez, no sabes qué ventana te está esperando, y la sesión del martes pasado está «por ahí».

makit cambia la unidad: **el objeto es la sesión, no la ventana.** Lee los registros de sesión que Claude Code, Codex y opencode ya escriben, de modo que cada sesión aparece en la lista sea cual sea el terminal donde se inició, con su proyecto, su estado y su historial, y sigue apareciendo después de que la ventana haya desaparecido.

Unix resolvió hace mucho el mismo problema para los procesos con el control de trabajos. Esto es lo mismo, para sesiones de IA:

| Control de trabajos de Unix | makit |
|---|---|
| `jobs`: lista los trabajos y su estado | La lista de sesiones: en ejecución / esperándote / inactiva / detenida / archivada |
| `Stopped (tty input)`: bloqueado esperándote | **Esperando aprobación / una respuesta**, con una notificación |
| `fg %n`: traer uno de vuelta | Reanudar con un clic, en su directorio original |
| Cierras el terminal y el trabajo desaparece | El registro de la sesión está en el disco: sobrevive a la ventana, a un reinicio y a una carpeta renombrada |

## Qué hace

### No pierdas nunca una sesión
Escanea `~/.claude` y `~/.codex`, agrupa las sesiones por proyecto o por estado y busca en todas ellas. Aparecen las sesiones iniciadas en cualquier terminal, incluidas las que se detuvieron hace mucho. Nada que migrar y nada que subir.

### Sabe quién te está esperando
Un indicador de estado en cada sesión y una notificación de escritorio cuando una necesita aprobación o una respuesta (Claude Code; instala el hook desde Ajustes). Abre diez sesiones y mira un solo lugar en lugar de diez ventanas.

### Retoma donde lo dejaste
Reanuda una sesión en su directorio de trabajo original. Si ese directorio se eliminó o se movió, makit reconstruye el vínculo para que una sesión de Claude Code no se «pierda».

### Léelo de nuevo, con el texto reajustado *(experimental, desactivado por defecto)*
La salida del agente se ajusta con saltos de línea fijos al ancho con el que se escribió. Activa la vista reajustable en Ajustes y el historial se vuelve a maquetar a partir del archivo de sesión al cambiar el tamaño de la ventana, mientras que la parte en vivo sigue siendo un terminal real.

### Terminales divididos
Divisiones en forma de árbol que redimensionas arrastrando, para vigilar varias sesiones en una sola pantalla.

## Además

- **Ligero**: Rust nativo + GPUI, no una página web empaquetada. Instalador de 7.7 MB (una sola arquitectura), unos 15 MB el universal.
- **Rápido**: la lista de sesiones está lista en unos 0.6–0.9 s con hasta 5,000 sesiones; cada registro nuevo en una conversación muy larga cuesta unos 0.04 ms (datos y método en «Rendimiento» más abajo).
- **Nueve idiomas**: chino, inglés, japonés, coreano, español, francés, portugués, alemán y árabe (por ahora maquetado de izquierda a derecha). La interfaz sigue por defecto el idioma del sistema; cámbialo en Ajustes. Salvo el chino y el inglés, los textos están traducidos automáticamente y aún no han sido revisados por hablantes nativos, así que las correcciones son bienvenidas.
- **Bonito**: varios temas integrados muy cuidados, con compatibilidad para importar temas de iTerm2. Siguen el ajuste claro / oscuro del sistema.
- **Multiplataforma**: macOS + Windows (versión preliminar); Linux llegará en la 0.3.

<p align="center"><img src="screenshots/demo-search.es.gif" alt="⌘K: busca en todas las sesiones y reanúdalas" width="720"><br><sub>⌘K: busca en todas las sesiones y reanúdalas</sub></p>

<p align="center"><img src="screenshots/demo-wait.gif" alt="Una sesión pasa de ejecutándose a esperando aprobación" width="720"><br><sub>Una sesión pasa de ejecutándose a esperando aprobación</sub></p>

<p align="center"><img src="screenshots/demo-switch.es.gif" alt="Cambio entre paneles y pestañas" width="720"><br><sub>Cambio entre paneles y pestañas</sub></p>

### Capturas de pantalla

<table>
  <tr>
    <td><img src="screenshots/light.jpg" alt="Tema claro: GitHub Light"></td>
    <td><img src="screenshots/catppuccin.jpg" alt="Tema oscuro: Catppuccin Mocha"></td>
    <td><img src="screenshots/dayfox.jpg" alt="Tema claro: Dayfox"></td>
  </tr>
  <tr>
    <td align="center">GitHub Light</td>
    <td align="center">Catppuccin Mocha</td>
    <td align="center">Dayfox</td>
  </tr>
</table>

### Rendimiento

Con una barra lateral de **1,200 sesiones** (60 proyectos × 20 sesiones):

<p align="center">
  <img src="screenshots/stress-1200-sessions.es.jpg" alt="Barra lateral con 1,200 sesiones" width="640">
</p>

**Tamaño**

| Métrica | Medido |
|---|---|
| Instalador (`.dmg`, una sola arquitectura) | 7.7 MB |
| Ejecutable (una sola arquitectura) | 18.9 MB |
| Instalador universal (Intel + Apple Silicon) | unos 15 MB |

**Arranque y memoria con muchas sesiones**

«Lista de sesiones lista» es el tiempo desde el inicio del proceso hasta que la lista de sesiones está disponible para la barra lateral. «En frío» es el primer arranque (sin caché de escaneo); «en caliente» es la mediana (mín.–máx.) de los arranques siguientes. La memoria es la memoria residente 8 s después del arranque.

| Escenario | Sesiones | En disco | En frío | En caliente | Memoria de makit |
|---|---|---|---|---|---|
| Sesiones pequeñas | 24 | 1 MB | 561 ms | 616 (562–745) ms | 55 MB |
| Sesiones pequeñas | 600 | 3 MB | 778 ms | 594 (560–742) ms | 57 MB |
| Sesiones pequeñas | 1,200 | 5 MB | 736 ms | 691 (587–753) ms | 59 MB |
| Sesiones pequeñas | 5,000 | 20 MB | 1,049 ms | 890 (770–1,450) ms | 73 MB |
| Sesiones de 2 MB | 200 | 401 MB | 1,644 ms | 703 (513–1,325) ms | 57 MB |
| Sesiones de 1 MB | 1,000 | 1,004 MB | 3,258 ms | 1,519 (864–4,634) ms | 67 MB |
| 8 paneles de terminal, cada uno con un shell | 24 | 1 MB | 595 ms | 724 (636–949) ms | 64 MB (80 MB con los 8 shells) |

**Una conversación muy larga** (abierta en la vista de conversación: primera lectura completa y luego el coste de cada registro añadido, 3 ejecuciones):

| Archivo de sesión | Elementos de la conversación | Primera lectura completa | Cada registro nuevo después |
|---|---|---|---|
| 5 MB | 2,774 | 24–30 ms | 0.05–0.06 ms |
| 50 MB | 27,733 | 230–236 ms | 0.04–0.05 ms |
| 200 MB | 110,931 | 0.93–0.97 s | 0.04 ms |

**Condiciones de la prueba**: Intel Core i7-1068NG7 (2.3 GHz, 4 núcleos), macOS 26.6.2, compilación release, una sola arquitectura. El equipo no estaba completamente inactivo (había un IDE y otras herramientas en ejecución), de ahí los rangos.

**Notas**:
- La primera lectura de una conversación larga es lineal respecto a su tamaño. Cada actualización *posterior* es de tiempo constante en el caso habitual (registros nuevos añadidos al final de la conversación). Un retroceso, o una respuesta cuyos bloques de llamadas a herramientas en paralelo se ramifican, reconstruye la vista una vez, lo que supone unos 23 ms con 50 MB. Antes de #269, cada actualización recorría de nuevo toda la conversación (unos 1.4 ms con 5 MB, unos 110 ms con 200 MB). Las cifras de la primera lectura se volvieron a medir en el mismo equipo en otro momento, por lo que no son una comparación exacta con la medición anterior.
- Los archivos de sesión son sintéticos (registros alternos de usuario / asistente de unos 1.7 KB, enlazados como en una sesión real), no conversaciones reales.
- «En caliente» usa la caché de escaneo que makit escribió en la ejecución anterior. Si una ejecución se detuvo antes de que se volcara la caché, el siguiente arranque se comporta como uno en frío, por eso el rango en caliente puede ser amplio.
- Estas cifras proceden de un equipo Intel. Apple Silicon no se ha probado y puede rendir mejor.
- Aún sin medir: la latencia de desplazamiento y de búsqueda con una lista enorme, y el rendimiento con salidas de terminal muy grandes.
- Para reproducirlo: `bash native/scripts/bench.sh` (usa la app empaquetada por `bundle.sh`; para un solo archivo largo, usa `python3 native/scripts/fake-sessions.py /tmp/mk 1 1 en 51200`, que genera una sesión de 50 MB).

---

## Nombre e historia

**makit** tiene dos significados: *make it* (hacerlo realidad) y *make + kit* (un conjunto de herramientas para sacar las cosas adelante). El lema es **Make It Happen**.

El origen es muy concreto: es miércoles por la tarde y estás trabajando en la función de inicio de sesión. En pantalla tienes un editor, un terminal y dos o tres sesiones de programación con IA: una esperando tu aprobación, otra que acaba de terminar y otra que lleva parada desde ayer. Al día siguiente no recuerdas en qué punto quedó la conversación de ayer y tienes que rebuscar entre decenas de conversaciones la que trataba de «login»; o bien las ventanas de terminal están desperdigadas por todas partes y la única forma de saber cuál sigue viva y cuál te está esperando es abrirlas una por una.

Las herramientas de IA se organizan en torno a **sesiones**, mientras que los desarrolladores piensan en **tareas**: «¿está terminada la función de inicio de sesión?», no «¿dónde está la sesión número 5?». makit empieza por el paso más básico: reunir las sesiones dispersas en una sola interfaz, hacer visible su estado y dejarte volver a cualquiera de ellas con un clic.

---

<a id="install"></a>
## Instalación

### Descarga

macOS tiene un paquete universal; Intel y Apple Silicon comparten el mismo archivo. Con cada versión también se adjunta un zip de la versión preliminar para Windows.

**[→ Descarga la última versión desde Releases](https://github.com/nicholas-hoult/makit/releases/latest)** (`makit-<version>-universal.dmg`, unos 15 MB; `-arm64` y `-x64` pesan aproximadamente la mitad, si sabes qué chip tiene tu Mac)

Descarga el `.dmg`, ábrelo y arrastra makit a Aplicaciones.

### Homebrew

```bash
brew install --cask nicholas-hoult/tap/makit
```

Homebrew instala la misma app firmada y notarizada.

<a id="first-launch-unsigned-this-step-is-required"></a>
### Primer inicio

Desde la 0.2.7 la app está firmada con un Apple Developer ID y notarizada por Apple: haz doble clic en `makit.app` y se abre. No hay nada que permitir.

**Las versiones anteriores (antes de la 0.2.7) no están firmadas.** macOS las bloquea en el primer inicio; elige una de estas dos opciones:

**Opción 1: permitirla en Ajustes del Sistema**

1. Haz doble clic en `makit.app`. Verás un aviso de «no se puede abrir»; pulsa «Aceptar»
2. Abre **Ajustes del Sistema → Privacidad y seguridad** y desplázate hacia abajo; verás «makit se ha bloqueado»
3. Pulsa **Abrir igualmente** y confirma una vez más

**Opción 2: quitar la marca de cuarentena desde la línea de comandos**

Si el mensaje dice «**está dañado y no se puede abrir**» (habitual en paquetes descargados con un navegador), ejecuta:

```bash
xattr -dr com.apple.quarantine /Applications/makit.app
```

Después, haz doble clic para abrirla como de costumbre.

> Estos pasos solo se aplican a las versiones sin firmar. Si no te sientes cómodo con ello, todo el código fuente está aquí mismo y puedes compilarlo tú mismo (consulta el final de esta página).

### Requisitos previos

makit gestiona CLIs de IA **que ya tienes instalados**, así que necesitas al menos uno de ellos:

- [Claude Code](https://claude.ai/code)
- [Codex](https://github.com/openai/codex)
- [opencode](https://opencode.ai)

Si no tienes ninguno instalado, makit se abrirá vacío.

---

<a id="quick-start"></a>
## Inicio rápido

1. Abre makit; las sesiones que ha encontrado aparecen listadas a la izquierda
2. `⌘K` para buscar un proyecto o una tarea, Intro para reanudar
3. `⌘T` abre una nueva pestaña de terminal; también puedes escribir `claude` o `codex` en ella
4. `⌘D` divide a izquierda/derecha para ver dos sesiones en una misma pantalla

---

<a id="keyboard-shortcuts"></a>
## Atajos de teclado

Los más habituales:

| Tecla | Acción |
|---|---|
| `⌘K` | Paleta de comandos: busca proyectos / tareas, Intro para reanudar una sesión |
| `⌘T` | Nueva pestaña de terminal |
| `⌘D` / `⌘⇧D` | Dividir izquierda/derecha / arriba/abajo |
| `⌘L` | Localizar en la barra lateral la sesión de la pestaña actual |
| `⌘,` | Ajustes |

<details>
<summary>Todos los atajos</summary>

**Sesiones**

| Tecla | Acción |
|---|---|
| `⌘K` | Paleta de comandos: busca proyectos / tareas, Intro para reanudar una sesión |
| `⌘⇧F` | Enfocar el cuadro de búsqueda de la barra lateral |
| `⌘L` | Localizar en la barra lateral la sesión de la pestaña actual |
| `⌘B` | Contraer / expandir la barra lateral |
| `⌘I` | Centro de notificaciones |
| `⌘R` | Volver a escanear la lista de sesiones |
| `⌘,` | Ajustes |

**Pestañas**

| Tecla | Acción |
|---|---|
| `⌘T` | Nueva pestaña de terminal |
| `⌘W` | Cerrar la pestaña actual (junto con los procesos que se ejecutan en ella) |
| `⌘1` ~ `⌘9` | Cambiar a la N.ª pestaña de la división actual |
| `⌘[` `⌘]`, `⌘←` `⌘→` | Pestaña anterior / siguiente (da la vuelta al llegar al final) |
| `⌃Tab`, `⌃⇧Tab` | Igual que lo anterior |

**Divisiones**

| Tecla | Acción |
|---|---|
| `⌘D` | Dividir izquierda/derecha |
| `⌘⇧D` | Dividir arriba/abajo |
| `⌥⌘1` ~ `⌥⌘9` | Cambiar a la N.ª división |
| `⌥⌘` + teclas de flecha | Cambiar a la división adyacente |
| `⌥⌘↩` | Maximizar / restaurar la división actual |

**En el terminal**

| Tecla | Acción |
|---|---|
| `⌘F` | Buscar en el terminal actual |
| `⌘=` `⌘-` `⌘0` | Aumentar / reducir / restablecer el tamaño de fuente |
| `⌘` + clic en una ruta | Abrir ese archivo o directorio (las rutas relativas se resuelven respecto al directorio actual) |

> **Las combinaciones que empiezan por `⌃` nunca se interceptan**: `⌃C`, `⌃R`, `⌃L`, `⌃D`, etc. llegan sin cambios al programa del terminal; makit no las captura. La única excepción es `⌃Tab` para cambiar de pestaña.

La lista completa está en el panel de Ajustes de la app.

</details>

---

## Qué CLIs de IA son compatibles

Tres, pero **sus capacidades difieren**, así que léelo antes de instalar:

| | Claude Code | Codex | opencode |
|---|---|---|---|
| Escanear las sesiones existentes en este equipo | ✅ | ✅ | ✅ |
| Reanudar sesiones anteriores | ✅ | ✅ | ✅ |
| Iniciar sesiones nuevas | ✅ | ✅ | ✅ |
| Estado en ejecución | ✅ | ✅ (mientras un proceso de codex tiene la sesión abierta) | ✅ |
| Estado ocupado | ✅ | ❌ se muestra como inactiva | ✅ |
| Estado «esperándote» | ✅ | ❌ | ❌ |
| Notificaciones de escritorio | ✅ | ❌ | ❌ |
| Tarjeta de detalle al pasar el cursor (directorio, rama, primer / último tema) | ✅ | ✅ | sin verificar |
| Reanudar después de eliminar el directorio de inicio | ✅ | N/A (Codex no indexa las sesiones por directorio) | sin verificar |

**Por qué la asimetría**: Claude Code escribe su estado en vivo en `~/.claude/sessions/<pid>.json`, que makit lee. Codex no tiene nada equivalente, así que makit solo ve si un proceso de codex tiene la sesión abierta: en ejecución o inactiva, nunca ocupada ni esperando. opencode guarda sus sesiones en una base de datos SQLite, que makit lee en modo de solo lectura (mediante la biblioteca SQLite del sistema) para mostrar los estados en ejecución y ocupado.

Las rutas de Codex y opencode se han probado menos en equipos reales que las de Claude Code; considera su visualización de estados como un mejor esfuerzo.

Otros CLIs (Gemini, etc.) no son compatibles por ahora.

---

<a id="what-it-touches-on-your-machine"></a>
## Qué toca en tu equipo

Una app que lee `~/.claude`: tienes derecho a saber exactamente qué hace. Esto es todo:

**Lee**

- `~/.claude/projects/`, `~/.claude/sessions/`, `~/.codex/sessions/` y la base de datos SQLite de opencode (solo lectura): escanea las sesiones existentes para construir la lista y los estados

**Escribe**

- `~/.claude/makit/`: los datos propios de makit: ajustes, registros de archivo, caché de iconos, registros (`logs/`, solo se conservan los últimos 7 días, sin contenido de conversaciones) y el socket usado para la comunicación del hook. Eliminarlo no afecta a tus sesiones
- `~/.claude/projects/`: **solo cuando pulsas reanudar en una sesión de Claude Code cuyo directorio de inicio se eliminó / renombró**, makit crea aquí un enlace simbólico para que Claude Code pueda encontrar la conversación en su ubicación original; en cualquier otro caso no escribe aquí
- `~/.claude/settings.json`: **solo se escribe cuando pulsas el botón «Instalar hook»**. Si no instalas el hook, makit no cambia ni un solo carácter

**Enlace local de sesiones (desactivado por defecto)**

- Solo después de activar «Permitir que otros programas de este Mac lean mis sesiones» en los ajustes: makit escucha en `~/.makit/link.sock` (el directorio es 0700 y el socket 0600, de modo que solo tu propio usuario puede conectarse). Entonces, otros programas de este equipo pueden listar tus sesiones y leer sus conversaciones, **solo en lectura**; a través de este enlace no se puede escribir nada en una sesión. Al desactivar el ajuste se cierra el socket y se elimina el archivo de inmediato.
- Un segundo ajuste, independiente, «Permitir también responder y aprobar sesiones» (desactivado por defecto, requiere el primero) permite a esos programas escribir una respuesta en una sesión que te está esperando, o aprobar / rechazar una solicitud de permiso. Solo escribe en sesiones abiertas en una pestaña de makit, y solo mientras la sesión está en un prompt, nunca mientras está trabajando.

**Red**

- Solo una petición: la primera vez que se muestra el icono de una herramienta, descarga el favicon de `anthropic.com` / `openai.com`, lo guarda en local y no vuelve a pedirlo
- No se sube nada, no hay telemetría y no hay cuenta

**Procesos**

- En los terminales que abres en makit, **cerrar la pestaña cierra todo lo que hay dentro**, incluidos los procesos en segundo plano que hayas lanzado a mano en esa pestaña (un servidor de desarrollo, por ejemplo). Es deliberado: una pestaña es una sesión y no debería seguir consumiendo memoria y tokens en segundo plano después de cerrarla. Ejecuta fuera de makit los procesos que quieras conservar.

---

## Preguntas frecuentes

### ¿En qué se diferencia de un terminal o de un multiplexor?
makit incluye terminales divididos, pero está organizado en torno a sesiones, no a ventanas: lista las sesiones iniciadas en cualquier lugar, conserva su historial y te dice cuál te está esperando. Úsalo junto con el terminal que prefieras.

### ¿Qué agentes son compatibles?
Claude Code, Codex y opencode. Las sesiones de los tres se pueden listar y reanudar. El estado «esperándote» y las notificaciones son, por ahora, solo para Claude Code.

### ¿Sube mis sesiones?
No. Lee archivos locales. La comprobación de actualizaciones solo solicita información de versión; no se envía nada sobre tus sesiones, rutas o proyectos.

### ¿Está firmada?
Sí, desde la 0.2.7: firmada con un Apple Developer ID y notarizada por Apple. El certificado lleva el nombre legal del autor, porque es una cuenta de desarrollador individual. Las versiones anteriores a la 0.2.7 no están firmadas; los pasos para abrirlas están en «Primer inicio».

---

## Problemas conocidos

Actualmente no hay problemas bloqueantes confirmados. Si te encuentras con algún problema, abre un issue e incluye la versión de makit (Ajustes → Acerca de), tu versión de macOS y el contenido de «Copiar diagnóstico».

---

## Hoja de ruta

- [x] Escaneo de sesiones, reanudación, visualización de estados
- [x] Terminales divididos, arrastre de pestañas
- [x] Paleta de comandos y búsqueda
- [x] Al cerrar una pestaña se limpia por completo el proceso de la sesión
- [ ] Guía de bienvenida en el primer inicio
- [ ] Notificaciones de actualización
- [x] Versión preliminar para Windows (zip adjunto a cada versión)
- [ ] Linux (0.3)

---

<a id="build-from-source"></a>
## Compilar desde el código fuente

```bash
git clone https://github.com/nicholas-hoult/makit.git
cd makit

# Development mode (use --fast for everyday work: dependencies are optimized, your own code stays debug; the first build takes a few minutes to twenty-some minutes)
bash native/scripts/dev.sh --fast

# Package the .app (release build, signed locally)
bash native/scripts/bundle.sh
# Output is at .worktrees/.target-gpui/release/bundle/makit.app (when run in the main directory); without .worktrees it is at native/target/release/bundle/
```

Requisitos: macOS, Rust estable.

Ejecuta las pruebas:

```bash
cargo test --manifest-path native/Cargo.toml   # main app
cargo test --manifest-path core/Cargo.toml     # session scanning, resume, and other core logic
```

---

## Stack tecnológico

Rust puro: la interfaz es [GPUI](https://www.gpui.rs/) (el framework de interfaz de Zed) y el núcleo del terminal es [alacritty_terminal](https://github.com/alacritty/alacritty). El resultado de la compilación es un `.app` autocontenido; Node y Rust no hacen falta después de instalarlo.

---

## Contribuir

- ⭐ Si te resulta útil, dale una **Star**; si quieres cambiar algo, haz un **Fork** y experimenta con libertad
- Si te encuentras con un problema o quieres una nueva función, abre un [Issue](https://github.com/nicholas-hoult/makit/issues) (la plantilla te recuerda adjuntar la versión y el diagnóstico)
- Si quieres que se integren tus cambios, abre un PR; para cambios más grandes, abre antes un Issue para hablarlo

---

<a id="license"></a>
## Licencia

Doble licencia, a tu elección:

- [MIT](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)

Salvo que indiques expresamente lo contrario, cualquier contribución que envíes a este proyecto se publica bajo la doble licencia anterior, sin términos adicionales.

Licencias de terceros: [dependencias de Rust](THIRD_PARTY_LICENSES.md), [temas de color integrados](THIRD_PARTY_THEMES.md).

## Agradecimientos

- [GPUI](https://www.gpui.rs/), [alacritty_terminal](https://github.com/alacritty/alacritty): la base de esta app
- [Claude Code](https://claude.ai/code): primero llegó la forma de trabajar que trajo, y solo después la necesidad de gestionar esa forma de trabajar
