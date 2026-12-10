<h1 align="center">makit</h1>

<p align="center"><b>AI 세션을 위한 고성능 터미널.</b></p>

<h2 align="center">Claude Code, Codex, opencode를 하나의 터미널에서.</h2>

<p align="center">
  makit은 AI 코딩 세션을 위해 만든 터미널입니다. 네이티브이면서 가볍습니다.<br>
  분할 화면과 탭으로 세션을 나란히 실행하고, 지난 세션은 모두 사이드바에 있어<br>
  클릭 한 번으로 하던 곳에서 이어갈 수 있으며, 사용자를 기다리는 세션에는 표시가 붙습니다.
</p>

[简体中文](README.zh-CN.md) | [English](README.md) | [日本語](README.ja.md) | 한국어 | [Español](README.es.md) | [Français](README.fr.md) | [Português](README.pt-BR.md) | [Deutsch](README.de.md) | [웹사이트](https://makit.unitysight.com/en/)

> 이 번역은 기계 번역이며 아직 한국어 원어민의 검수를 거치지 않았습니다. 수정 제안은 [Issues](https://github.com/nicholas-hoult/makit/issues)나 PR로 언제든 환영합니다.

<p align="center">
  <a href="#license"><img alt="라이선스: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg"></a>
  <img alt="플랫폼: macOS 및 Windows 프리뷰" src="https://img.shields.io/badge/platform-macOS%20%26%20Windows%20preview-lightgrey.svg">
  <img alt="Rust로 제작" src="https://img.shields.io/badge/built%20with-Rust-orange.svg">
  <img alt="상태: 0.1" src="https://img.shields.io/badge/version-0.1-green.svg">
</p>

<p align="center">
  <a href="#install">설치</a> ·
  <a href="#quick-start">빠른 시작</a> ·
  <a href="#keyboard-shortcuts">단축키</a> ·
  <a href="#what-it-touches-on-your-machine">개인정보</a> ·
  <a href="#build-from-source">소스에서 빌드</a>
</p>

**네이티브이고 가볍습니다(설치 파일 7.7 MB).** 보기 좋은 테마를 여러 개 내장하고 있으며 iTerm2 테마 가져오기도 지원합니다. Rust + GPUI로 만들어, 웹 페이지를 감싼 앱이 아닙니다. 로컬에서만 동작하며 아무것도 업로드하지 않습니다. **macOS + Windows(프리뷰), Linux는 0.3에서 지원 예정.** **Claude Code**, **Codex**, **opencode**를 지원합니다.

⭐ **유용하다면 Star나 Fork를 주시면 큰 힘이 됩니다.** 이상한 점이 있거나 원하는 기능이 있으면 [Issue](https://github.com/nicholas-hoult/makit/issues)를 열어 주세요. PR도 환영합니다.

<p align="center">
  <img src="screenshots/dark.ko.jpg" alt="makit: 왼쪽에는 시간별로 묶인 세션 목록, 오른쪽에는 분할된 터미널" width="900">
</p>

> **먼저 알아둘 세 가지**
> - macOS가 주력 빌드입니다(Intel + Apple Silicon 유니버설 패키지). Windows는 프리뷰이며, Linux는 0.3에서 지원할 계획입니다.
> - **서명 및 공증 완료**(0.2.7부터): 더블클릭만으로 열립니다. 0.2.7 이전 버전은 서명되어 있지 않습니다. 아래 "첫 실행"을 참고하세요.
> - 컴퓨터에 Claude Code, Codex 또는 opencode가 이미 설치되어 있어야 합니다. makit은 이들을 대체하지 않으며 세션을 관리할 뿐입니다.

---

## makit을 만든 이유

AI 코딩 세션은 터미널 창 안에 존재하는 대화입니다. 창을 닫거나, 폴더 이름을 바꾸거나, Mac을 재시작해도 대화는 디스크에 남아 있지만, 그 대화를 가리키는 것은 더 이상 없습니다. 프로젝트 몇 개를 동시에 진행하다 보면 어느 창이 사용자를 기다리는지 알 수 없고, 지난 화요일의 세션은 "어딘가"에 묻혀 버립니다.

makit은 기본 단위를 바꿉니다. **창이 아니라 세션이 대상입니다.** Claude Code, Codex, opencode가 이미 기록하는 세션 기록을 읽기 때문에, 어떤 터미널에서 시작했든 모든 세션이 프로젝트, 상태, 기록과 함께 목록에 나타나고, 창이 사라진 뒤에도 목록에 남습니다.

Unix는 프로세스에 대해 같은 문제를 오래전에 작업 제어(job control)로 해결했습니다. makit은 그것을 AI 세션에 적용한 것입니다.

| Unix 작업 제어 | makit |
|---|---|
| `jobs`: 작업과 상태를 나열 | 세션 목록: 실행 중 / 사용자 대기 중 / 유휴 / 중지됨 / 보관됨 |
| `Stopped (tty input)`: 사용자를 기다리며 멈춤 | **승인 / 답변 대기 중**, 알림과 함께 표시 |
| `fg %n`: 작업을 다시 포그라운드로 | 원래 디렉터리에서 클릭 한 번으로 이어서 실행 |
| 터미널을 닫으면 작업도 사라짐 | 세션 기록은 디스크에 남아 창을 닫거나, 재시작하거나, 폴더 이름을 바꿔도 유지됨 |

## 주요 기능

### 세션을 잃지 않습니다
`~/.claude`와 `~/.codex`를 스캔하여 세션을 프로젝트별 또는 상태별로 묶고, 전체에서 검색합니다. 어떤 터미널에서 시작한 세션이든, 오래전에 멈춘 세션까지 모두 나타납니다. 이전할 것도, 업로드할 것도 없습니다.

### 누가 기다리는지 알 수 있습니다
모든 세션에 상태 점이 표시되고, 승인이나 답변이 필요한 세션이 있으면 데스크톱 알림이 옵니다(Claude Code 한정이며, 설정에서 hook을 설치해야 합니다). 세션 열 개를 열어 두어도 창 열 개가 아니라 한 곳만 보면 됩니다.

### 하던 곳에서 이어갑니다
세션을 원래의 작업 디렉터리에서 다시 시작합니다. 해당 디렉터리가 삭제되었거나 옮겨졌다면 makit이 연결을 다시 만들어, Claude Code 세션이 "사라지지" 않게 합니다.

### 다시 읽기, 줄 바꿈 재배치 *(실험적 기능, 기본값은 꺼짐)*
에이전트의 출력은 작성 당시의 너비로 강제 줄 바꿈되어 있습니다. 설정에서 재배치 가능한 보기를 켜면, 창 크기를 조절할 때마다 세션 파일을 바탕으로 기록이 다시 배치되고, 실시간 부분은 실제 터미널로 유지됩니다.

### 분할 터미널
드래그로 크기를 조절하는 트리형 분할을 지원하므로, 한 화면에서 여러 세션을 지켜볼 수 있습니다.

## 그 밖의 특징

- **가벼움**: 웹 페이지를 감싼 것이 아닌, 네이티브 Rust + GPUI. 설치 파일 7.7 MB(단일 아키텍처), 유니버설은 약 15 MB.
- **빠름**: 세션이 최대 5,000개여도 세션 목록이 약 0.6~0.9초 만에 준비됩니다. 매우 긴 대화에서 새 기록 하나당 비용은 약 0.04 ms입니다(데이터와 측정 방법은 아래 "성능" 참고).
- **9개 언어**: 중국어, 영어, 일본어, 한국어, 스페인어, 프랑스어, 포르투갈어, 독일어, 아랍어(레이아웃은 당분간 왼쪽에서 오른쪽입니다). 인터페이스는 기본적으로 시스템 언어를 따르며, 설정에서 바꿀 수 있습니다. 중국어와 영어를 제외한 텍스트는 기계 번역이며 아직 원어민의 검수를 거치지 않았으므로, 수정 제안을 환영합니다.
- **보기 좋음**: 보기 좋은 테마를 여러 개 내장하고 있으며 iTerm2 테마 가져오기도 지원합니다. 시스템의 라이트 / 다크 설정을 따릅니다.
- **크로스 플랫폼**: macOS + Windows(프리뷰), Linux는 0.3에서 지원 예정.

<p align="center"><img src="screenshots/demo-search.ko.gif" alt="⌘K: 모든 세션을 검색하고 이어서 실행" width="900"><br><sub>⌘K: 모든 세션을 검색하고 이어서 실행</sub></p>

<p align="center"><img src="screenshots/demo-wait.gif" alt="세션이 실행 중에서 승인 대기 중으로 바뀜" width="720"><br><sub>세션이 실행 중에서 승인 대기 중으로 바뀜</sub></p>

<p align="center"><img src="screenshots/demo-switch.ko.gif" alt="패널과 탭 전환" width="900"><br><sub>패널과 탭 전환</sub></p>

### 스크린샷

<table>
  <tr>
    <td><img src="screenshots/light.jpg" alt="라이트 테마: GitHub Light"></td>
    <td><img src="screenshots/catppuccin.jpg" alt="다크 테마: Catppuccin Mocha"></td>
    <td><img src="screenshots/dayfox.jpg" alt="라이트 테마: Dayfox"></td>
  </tr>
  <tr>
    <td align="center">GitHub Light</td>
    <td align="center">Catppuccin Mocha</td>
    <td align="center">Dayfox</td>
  </tr>
</table>

### 성능

사이드바에 **세션 1,200개**(프로젝트 60개 × 세션 20개)가 있을 때:

<p align="center">
  <img src="screenshots/stress-1200-sessions.ko.jpg" alt="세션 1,200개가 있는 사이드바" width="640">
</p>

**크기**

| 항목 | 측정값 |
|---|---|
| 설치 파일(`.dmg`, 단일 아키텍처) | 7.7 MB |
| 실행 파일(단일 아키텍처) | 18.9 MB |
| 설치 파일, 유니버설(Intel + Apple Silicon) | 약 15 MB |

**세션이 많을 때의 시작 시간과 메모리**

"세션 목록 준비"는 프로세스 시작부터 사이드바에서 세션 목록을 사용할 수 있게 될 때까지의 시간입니다. "콜드"는 첫 실행(스캔 캐시 없음), "웜"은 이후 실행들의 중앙값(최소–최대)입니다. 메모리는 실행 8초 후의 상주 메모리입니다.

| 시나리오 | 세션 수 | 디스크 용량 | 콜드 | 웜 | makit 메모리 |
|---|---|---|---|---|---|
| 작은 세션 | 24 | 1 MB | 561 ms | 616 (562–745) ms | 55 MB |
| 작은 세션 | 600 | 3 MB | 778 ms | 594 (560–742) ms | 57 MB |
| 작은 세션 | 1,200 | 5 MB | 736 ms | 691 (587–753) ms | 59 MB |
| 작은 세션 | 5,000 | 20 MB | 1,049 ms | 890 (770–1,450) ms | 73 MB |
| 2 MB 세션 | 200 | 401 MB | 1,644 ms | 703 (513–1,325) ms | 57 MB |
| 1 MB 세션 | 1,000 | 1,004 MB | 3,258 ms | 1,519 (864–4,634) ms | 67 MB |
| 셸이 하나씩 있는 터미널 패널 8개 | 24 | 1 MB | 595 ms | 724 (636–949) ms | 64 MB (셸 8개 포함 시 80 MB) |

**매우 긴 대화 하나**(대화 보기에서 열었을 때: 첫 전체 읽기, 이어서 새로 추가된 기록 하나당 비용, 3회 실행):

| 세션 파일 | 대화 항목 수 | 첫 전체 읽기 | 이후 새 기록당 |
|---|---|---|---|
| 5 MB | 2,774 | 24–30 ms | 0.05–0.06 ms |
| 50 MB | 27,733 | 230–236 ms | 0.04–0.05 ms |
| 200 MB | 110,931 | 0.93–0.97 s | 0.04 ms |

**테스트 환경**: Intel Core i7-1068NG7(2.3 GHz, 4코어), macOS 26.6.2, 릴리스 빌드, 단일 아키텍처. 머신이 완전한 유휴 상태는 아니었고(IDE 등 다른 도구가 실행 중이었음), 그래서 값에 범위가 있습니다.

**참고**:
- 긴 대화를 처음 읽는 시간은 크기에 비례합니다. 이후의 각 업데이트는 일반적인 경우(대화 끝에 새 기록이 추가되는 경우) 상수 시간입니다. 되감기나, 병렬 도구 호출 블록이 갈라지는 응답은 보기를 한 번 다시 만들며, 50 MB에서 약 23 ms입니다. #269 이전에는 업데이트할 때마다 대화 전체를 다시 순회했습니다(5 MB에서 약 1.4 ms, 200 MB에서 약 110 ms). 첫 읽기 수치는 같은 머신에서 다른 시점에 다시 측정한 것이므로, 이전 측정과 동일 조건의 비교는 아닙니다.
- 세션 파일은 합성 데이터입니다(약 1.7 KB의 사용자 / 어시스턴트 기록이 번갈아 나오며 실제 세션처럼 연결됨). 실제 대화가 아닙니다.
- "웜"은 makit이 이전 실행에서 기록한 스캔 캐시를 사용합니다. 캐시가 기록되기 전에 실행이 중단되면 다음 실행은 콜드처럼 동작하며, 그래서 웜의 범위가 넓을 수 있습니다.
- 이 수치는 Intel 머신에서 얻은 것입니다. Apple Silicon은 테스트하지 않았으며 더 나을 수 있습니다.
- 아직 측정하지 않은 것: 거대한 목록에서의 스크롤 및 검색 지연, 매우 큰 터미널 출력의 처리량.
- 재현하려면: `bash native/scripts/bench.sh`(`bundle.sh`로 만든 패키지 앱을 사용합니다. 긴 파일 하나로 시험하려면 `python3 native/scripts/fake-sessions.py /tmp/mk 1 1 en 51200`을 사용하세요. 50 MB 세션 하나가 만들어집니다).

---

## 이름과 이야기

**makit**에는 두 가지 의미가 있습니다. *make it*(실현시키다)과 *make + kit*(일을 해내기 위한 도구 모음)입니다. 슬로건은 **Make It Happen**입니다.

시작은 아주 구체적입니다. 수요일 오후, 로그인 기능을 작업하고 있습니다. 화면에는 에디터와 터미널, 그리고 두세 개의 AI 코딩 세션이 있습니다. 하나는 승인을 기다리고, 하나는 막 끝났고, 하나는 어제부터 그대로입니다. 다음 날에는 어제의 논의가 어디까지 갔는지 기억나지 않아 수십 개의 대화를 뒤져 "로그인" 관련 대화를 찾아야 합니다. 아니면 터미널 창이 여기저기 흩어져 있어서, 어느 것이 아직 살아 있고 어느 것이 사용자를 기다리는지 알려면 하나씩 열어 보는 수밖에 없습니다.

AI 도구는 **세션** 중심으로 구성되어 있지만, 개발자는 **작업** 중심으로 생각합니다. "로그인 기능은 끝났나?"이지 "5번 세션은 어디 있지?"가 아닙니다. makit은 가장 기본적인 단계부터 시작합니다. 흩어진 세션을 하나의 인터페이스에 모으고, 상태를 눈에 보이게 하며, 클릭 한 번으로 어느 세션으로든 돌아갈 수 있게 합니다.

---

<a id="install"></a>
## 설치

### 다운로드

macOS용 유니버설 패키지가 있으며, Intel과 Apple Silicon이 같은 파일을 사용합니다. 각 릴리스에는 Windows 프리뷰 zip도 첨부되어 있습니다.

**[→ Releases에서 최신 버전 다운로드](https://github.com/nicholas-hoult/makit/releases/latest)** (`makit-<version>-universal.dmg`, 약 15 MB. 사용 중인 Mac의 칩을 안다면 크기가 절반 정도인 `-arm64`와 `-x64`도 있습니다)

`.dmg`를 내려받아 열고, makit을 Applications로 드래그하세요.

### Homebrew

```bash
brew install --cask nicholas-hoult/tap/makit
```

Homebrew도 동일하게 서명 및 공증된 앱을 설치합니다.

<a id="first-launch-unsigned-this-step-is-required"></a>
### 첫 실행

0.2.7부터 앱은 Apple Developer ID로 서명되고 Apple의 공증을 받았습니다. `makit.app`을 더블클릭하면 열립니다. 따로 허용할 것은 없습니다.

**이전 버전(0.2.7 이전)은 서명되어 있지 않습니다.** macOS가 첫 실행 시 차단하므로, 아래 두 방법 중 하나를 사용하세요.

**방법 1: 시스템 설정에서 허용**

1. `makit.app`을 더블클릭합니다. "열 수 없음" 안내가 나타나면 "완료"를 클릭합니다
2. **시스템 설정 → 개인정보 보호 및 보안**을 열고 아래로 스크롤하면 "makit이(가) 차단되었습니다"가 보입니다
3. **그래도 열기**를 클릭한 뒤, 한 번 더 확인합니다

**방법 2: 명령줄에서 격리 플래그 제거**

"**손상되었기 때문에 열 수 없습니다**"라는 메시지가 나오면(브라우저로 내려받은 패키지에서 흔합니다) 다음을 실행하세요.

```bash
xattr -dr com.apple.quarantine /Applications/makit.app
```

그런 다음 평소처럼 더블클릭해서 엽니다.

> 이 절차는 서명되지 않은 버전에만 해당합니다. 그것이 내키지 않는다면 소스가 모두 여기에 있으니 직접 빌드할 수 있습니다(이 페이지 끝부분 참고).

### 사전 요구 사항

makit은 **이미 설치해 둔** AI CLI를 관리하므로, 아래 중 최소 하나가 필요합니다.

- [Claude Code](https://claude.ai/code)
- [Codex](https://github.com/openai/codex)
- [opencode](https://opencode.ai)

아무것도 설치되어 있지 않으면 makit을 열어도 비어 있습니다.

---

<a id="quick-start"></a>
## 빠른 시작

1. makit을 열면 발견된 세션이 왼쪽에 나열됩니다
2. `⌘K`로 프로젝트나 작업을 검색하고, Enter로 이어서 실행합니다
3. `⌘T`로 새 터미널 탭을 엽니다. 거기서 `claude`나 `codex`를 바로 입력해도 됩니다
4. `⌘D`로 좌우 분할하면 한 화면에서 세션 두 개를 볼 수 있습니다

---

<a id="keyboard-shortcuts"></a>
## 단축키

가장 자주 쓰는 단축키:

| 키 | 동작 |
|---|---|
| `⌘K` | 명령 팔레트: 프로젝트 / 작업 검색, Enter로 세션 이어서 실행 |
| `⌘T` | 새 터미널 탭 |
| `⌘D` / `⌘⇧D` | 좌우 분할 / 상하 분할 |
| `⌘L` | 현재 탭의 세션을 사이드바에서 찾기 |
| `⌘,` | 설정 |

<details>
<summary>전체 단축키</summary>

**세션**

| 키 | 동작 |
|---|---|
| `⌘K` | 명령 팔레트: 프로젝트 / 작업 검색, Enter로 세션 이어서 실행 |
| `⌘⇧F` | 사이드바 검색창으로 포커스 이동 |
| `⌘L` | 현재 탭의 세션을 사이드바에서 찾기 |
| `⌘B` | 사이드바 접기 / 펼치기 |
| `⌘I` | 알림 센터 |
| `⌘R` | 세션 목록 다시 스캔 |
| `⌘,` | 설정 |

**탭**

| 키 | 동작 |
|---|---|
| `⌘T` | 새 터미널 탭 |
| `⌘W` | 현재 탭 닫기(그 안에서 실행 중인 프로세스도 함께 종료) |
| `⌘1` ~ `⌘9` | 현재 분할 영역의 N번째 탭으로 전환 |
| `⌘[` `⌘]`, `⌘←` `⌘→` | 이전 / 다음 탭(끝에서 처음으로 순환) |
| `⌃Tab`, `⌃⇧Tab` | 위와 동일 |

**분할**

| 키 | 동작 |
|---|---|
| `⌘D` | 좌우 분할 |
| `⌘⇧D` | 상하 분할 |
| `⌥⌘1` ~ `⌥⌘9` | N번째 분할 영역으로 전환 |
| `⌥⌘` + 방향키 | 인접한 분할 영역으로 전환 |
| `⌥⌘↩` | 현재 분할 영역 최대화 / 복원 |

**터미널 안에서**

| 키 | 동작 |
|---|---|
| `⌘F` | 현재 터미널에서 검색 |
| `⌘=` `⌘-` `⌘0` | 글꼴 크기 확대 / 축소 / 초기화 |
| `⌘` + 경로 클릭 | 해당 파일이나 디렉터리 열기(상대 경로는 현재 디렉터리를 기준으로 해석) |

> **`⌃`로 시작하는 조합은 절대 가로채지 않습니다**: `⌃C`, `⌃R`, `⌃L`, `⌃D` 등은 그대로 터미널 안의 프로그램에 전달되며, makit은 이를 잡아채지 않습니다. 유일한 예외는 탭 전환용 `⌃Tab`입니다.

전체 목록은 앱의 설정 패널에 있습니다.

</details>

---

## 지원하는 AI CLI

세 가지를 지원하지만 **기능에는 차이가 있으므로**, 설치하기 전에 읽어 보세요.

| | Claude Code | Codex | opencode |
|---|---|---|---|
| 이 머신의 기존 세션 스캔 | ✅ | ✅ | ✅ |
| 지난 세션 이어서 실행 | ✅ | ✅ | ✅ |
| 새 세션 시작 | ✅ | ✅ | ✅ |
| 실행 중 상태 | ✅ | ✅ (codex 프로세스가 세션을 열고 있는 동안) | ✅ |
| 작업 중 상태 | ✅ | ❌ 유휴로 표시 | ✅ |
| 사용자 대기 중 상태 | ✅ | ❌ | ❌ |
| 데스크톱 알림 | ✅ | ❌ | ❌ |
| 마우스를 올렸을 때의 상세 카드(디렉터리, 브랜치, 처음 / 마지막 주제) | ✅ | ✅ | 미검증 |
| 시작 디렉터리가 삭제된 뒤 이어서 실행 | ✅ | 해당 없음(Codex는 세션을 디렉터리별로 색인하지 않음) | 미검증 |

**차이가 나는 이유**: Claude Code는 실시간 상태를 `~/.claude/sessions/<pid>.json`에 기록하며 makit이 이를 읽습니다. Codex에는 이에 해당하는 것이 없어서, makit은 codex 프로세스가 세션을 열고 있는지만 알 수 있습니다. 즉 실행 중인지 유휴인지만 알 수 있고, 작업 중이나 대기 중은 알 수 없습니다. opencode는 세션을 SQLite 데이터베이스에 보관하며, makit은 이를 읽기 전용으로(시스템 SQLite 라이브러리를 통해) 읽어 실행 중과 작업 중 상태를 표시합니다.

Codex와 opencode 경로는 Claude Code에 비해 실제 머신에서의 테스트가 적습니다. 상태 표시는 최선의 노력(best-effort) 수준으로 봐 주세요.

그 밖의 CLI(Gemini 등)는 당분간 지원하지 않습니다.

---

<a id="what-it-touches-on-your-machine"></a>
## 사용자 머신에서 건드리는 것

`~/.claude`를 읽는 앱이라면, 정확히 무엇을 하는지 알 권리가 있습니다. 전부 아래와 같습니다.

**읽기**

- `~/.claude/projects/`, `~/.claude/sessions/`, `~/.codex/sessions/`, opencode의 SQLite 데이터베이스(읽기 전용) — 기존 세션을 스캔하여 목록과 상태를 만듭니다

**쓰기**

- `~/.claude/makit/` — makit 자체의 데이터: 설정, 보관 기록, 아이콘 캐시, 로그(`logs/`, 최근 7일치만 보관하며 대화 내용은 포함하지 않음), hook 통신에 쓰는 소켓. 삭제해도 세션에는 영향이 없습니다
- `~/.claude/projects/` — **시작 디렉터리가 삭제되었거나 이름이 바뀐 Claude Code 세션에서 이어서 실행을 클릭했을 때만** makit이 여기에 심볼릭 링크를 만들어, Claude Code가 원래 위치에서 대화를 찾을 수 있게 합니다. 그 외에는 여기에 쓰지 않습니다
- `~/.claude/settings.json` — **"hook 설치" 버튼을 클릭했을 때만 기록합니다**. hook을 설치하지 않으면 makit은 이 파일의 글자 하나도 바꾸지 않습니다

**로컬 세션 링크(기본값은 꺼짐)**

- 설정에서 "이 Mac의 다른 프로그램이 내 세션을 읽도록 허용"을 켠 뒤에만: makit이 `~/.makit/link.sock`에서 수신 대기합니다(디렉터리는 0700, 소켓은 0600이므로 사용자 본인만 연결할 수 있습니다). 그러면 이 머신의 다른 프로그램이 사용자의 세션을 나열하고 대화를 읽을 수 있으며, **읽기 전용**입니다. 이 경로로는 세션에 아무것도 입력할 수 없습니다. 설정을 끄면 소켓이 닫히고 파일이 즉시 삭제됩니다.
- 별도의 두 번째 설정인 "답변과 승인도 허용"(기본값은 꺼짐이며 첫 번째 설정이 켜져 있어야 함)을 켜면, 그 프로그램들이 사용자를 기다리는 세션에 답변을 입력하거나 권한 요청을 승인 / 거부할 수 있습니다. makit 탭에서 열려 있는 세션에만 쓸 수 있고, 세션이 프롬프트 상태일 때만 가능하며, 작업 중에는 불가능합니다.

**네트워크**

- 요청은 딱 하나입니다. 도구 아이콘을 처음 표시할 때 `anthropic.com` / `openai.com`에서 파비콘을 내려받아 로컬에 저장하고, 다시는 요청하지 않습니다
- 업로드하는 것은 없고, 텔레메트리도 없으며, 계정도 없습니다

**프로세스**

- makit에서 연 터미널은 **탭을 닫으면 그 안의 모든 것이 종료됩니다** — 해당 탭에서 직접 실행한 백그라운드 프로세스(예: 개발 서버)도 포함됩니다. 이는 의도된 동작입니다. 탭은 곧 세션이며, 닫은 뒤에도 백그라운드에서 메모리와 토큰을 계속 소모해서는 안 되기 때문입니다. 계속 유지하려는 프로세스는 makit 밖에서 실행하세요.

---

## FAQ

### 터미널이나 멀티플렉서와 무엇이 다른가요?
makit에도 분할 터미널이 있지만, 창이 아니라 세션을 중심으로 구성되어 있습니다. 어디서 시작했든 세션을 나열하고, 기록을 보관하며, 어느 세션이 기다리고 있는지 알려 줍니다. 좋아하는 터미널과 함께 사용하세요.

### 어떤 에이전트를 지원하나요?
Claude Code, Codex, opencode입니다. 세 가지 모두 세션을 나열하고 이어서 실행할 수 있습니다. "사용자 대기 중" 상태와 알림은 현재 Claude Code에서만 지원합니다.

### 내 세션을 업로드하나요?
아니요. 로컬 파일을 읽습니다. 업데이트 확인은 버전 정보만 요청하며, 세션, 경로, 프로젝트에 관한 정보는 전혀 전송하지 않습니다.

### 서명되어 있나요?
네, 0.2.7부터 Apple Developer ID로 서명되고 Apple의 공증을 받았습니다. 개인 개발자 계정이므로 인증서에는 작성자의 법적 이름이 들어 있습니다. 0.2.7 이전 버전은 서명되어 있지 않으며, 여는 방법은 "첫 실행"에 있습니다.

---

## 알려진 문제

현재 확인된 치명적인 문제는 없습니다. 문제가 발생하면 이슈를 열고 makit 버전(설정 → 정보), macOS 버전, "진단 정보 복사"의 내용을 함께 알려 주세요.

---

## 로드맵

- [x] 세션 스캔, 이어서 실행, 상태 표시
- [x] 분할 터미널, 탭 드래그
- [x] 명령 팔레트와 검색
- [x] 탭을 닫으면 세션 프로세스를 완전히 정리
- [ ] 첫 실행 온보딩
- [ ] 업데이트 알림
- [x] Windows 프리뷰(각 릴리스에 zip 첨부)
- [ ] Linux (0.3)

---

<a id="build-from-source"></a>
## 소스에서 빌드

```bash
git clone https://github.com/nicholas-hoult/makit.git
cd makit

# Development mode (use --fast for everyday work: dependencies are optimized, your own code stays debug; the first build takes a few minutes to twenty-some minutes)
bash native/scripts/dev.sh --fast

# Package the .app (release build, signed locally)
bash native/scripts/bundle.sh
# Output is at .worktrees/.target-gpui/release/bundle/makit.app (when run in the main directory); without .worktrees it is at native/target/release/bundle/
```

요구 사항: macOS, Rust stable.

테스트 실행:

```bash
cargo test --manifest-path native/Cargo.toml   # main app
cargo test --manifest-path core/Cargo.toml     # session scanning, resume, and other core logic
```

---

## 기술 스택

순수 Rust입니다. UI는 [GPUI](https://www.gpui.rs/)(Zed의 UI 프레임워크)이고, 터미널 코어는 [alacritty_terminal](https://github.com/alacritty/alacritty)입니다. 빌드 결과물은 독립 실행형 `.app`이며, 설치한 뒤에는 Node도 Rust도 필요하지 않습니다.

---

## 기여하기

- ⭐ 유용하다면 **Star**를 눌러 주세요. 바꾸고 싶은 부분이 있다면 **Fork**해서 마음껏 손보세요
- 문제가 생기거나 새 기능이 필요하면 [Issue](https://github.com/nicholas-hoult/makit/issues)를 열어 주세요(템플릿이 버전과 진단 정보를 첨부하도록 안내합니다)
- 변경 사항을 반영하고 싶다면 PR을 열어 주세요. 큰 변경은 먼저 Issue로 논의해 주세요

---

<a id="license"></a>
## 라이선스

이중 라이선스이며, 사용자가 선택할 수 있습니다.

- [MIT](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)

명시적으로 달리 밝히지 않는 한, 이 프로젝트에 제출하는 모든 기여는 추가 조건 없이 위의 이중 라이선스로 배포됩니다.

서드파티 라이선스: [Rust 의존성](THIRD_PARTY_LICENSES.md), [내장 색상 테마](THIRD_PARTY_THEMES.md).

## 감사의 말

- [GPUI](https://www.gpui.rs/), [alacritty_terminal](https://github.com/alacritty/alacritty) — 이 앱의 토대
- [Claude Code](https://claude.ai/code) — 그것이 가져온 작업 방식이 먼저였고, 그 작업 방식을 관리할 필요는 그 뒤에 생겼습니다
