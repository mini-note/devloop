# DevLoop

Claude Code, OpenAI Codex CLI, Google Antigravity에서 공통으로 쓰는 경량 AI 개발·운영 워크플로입니다.

**PLAN → TEST → IMPLEMENT → REVIEW → VERIFY → REMEMBER → IMPROVE**

- **Skills**가 분석·구현·리뷰·지식 추출 같은 AI 작업을 맡습니다. (`skills/`, Agent Skills 표준 `SKILL.md`)
- **Rust CLI** `devloop`가 결정론적인 일만 맡습니다: 설치, 설정, 작업 상태, 단계 전환 검사, 검증 명령 실행과 결과 기록.
- **프로젝트 데이터**는 각 프로젝트의 `.devloop/`에 둡니다. 서버, 데이터베이스, 별도 런타임은 없습니다.

`devloop`는 AI를 실행하지 않습니다. AI 작업은 각 플랫폼의 DevLoop Skill이 수행하고, CLI는 그 과정을 기록하고 검사합니다.

## 설치

Rust stable이 필요합니다. 1.100.1에서 빌드하고 테스트했습니다. 표준 라이브러리의 파일 잠금(`File::lock`, 1.89에서 안정화)을 쓰므로 그보다 낮은 버전에서는 빌드되지 않으며, 1.89~1.99는 시험하지 않았습니다.

```bash
git clone <이 저장소> devloop && cd devloop
cargo install --path .          # ~/.cargo/bin/devloop
```

Skill 파일은 바이너리에 포함되어 있어, 설치 후에는 저장소 위치와 무관하게 동작합니다.

```bash
# 무엇이 설치될지 먼저 확인
devloop install --target all --scope global --dry-run

# 사용자 전역 설치 (감지된 플랫폼만)
devloop install --target all --scope global
devloop install --target claude --scope global      # 플랫폼 하나만: claude | codex | antigravity

# 프로젝트 단위 설치 (저장소에 커밋해서 팀과 공유 가능)
devloop install --target all --scope project
```

업데이트는 저장소를 갱신한 뒤 `cargo install --path .`와 `devloop install ...`을 다시 실행합니다. DevLoop가 설치했고 사용자가 수정하지 않은 파일만 갱신됩니다.

## 빠른 시작

```bash
cd my-project
devloop init                 # .devloop/ 생성, 빌드 파일에서 검증 명령 후보 탐지
devloop config               # 탐지된 검증 명령 확인
```

그다음 AI 플랫폼에서 Skill을 호출합니다.

| 플랫폼 | 전체 워크플로 호출 | 단계별 호출 |
|---|---|---|
| Claude Code | `/devloop <작업>` | `/devloop-plan`, `/devloop-review` 등 |
| Codex CLI | `$devloop <작업>` 또는 `/skills`에서 선택 | `$devloop-plan` 등 |
| Antigravity | `/devloop <작업>` | `/devloop-plan` 등 |

"devloop으로 ○○ 해줘"처럼 자연어로 요청해도 각 플랫폼이 Skill 설명을 보고 선택할 수 있습니다.

Skill은 단계마다 `devloop` 명령을 실행합니다. 매번 승인 창이 뜨지 않게 하려면 플랫폼의 권한 설정에서 `devloop` 명령을 미리 허용해 두세요. 예를 들어 Claude Code에서는 `Bash(devloop:*)` 허용 규칙을 추가합니다. Antigravity CLI의 터미널 샌드박스는 `devloop` 실행 자체를 막았고, 샌드박스 밖 실행을 승인하자 정상 동작했습니다(아래 "플랫폼 검증 상태").

`devloop` Skill 하나를 호출하면 7단계가 한 요청 안에서 이어집니다. 단계 사이에 승인을 묻지 않습니다(운영 변경 등 명시적 승인이 필요한 작업은 예외). 단계별 Skill을 따로 실행하면 그 단계만 수행하며, 전체 워크플로를 완료한 것으로 처리하지 않습니다.

## 명령

| 명령 | 역할 |
|---|---|
| `devloop install --target <all\|claude\|codex\|antigravity> --scope <global\|project> [--dry-run]` | Skill과 Reviewer 설치 |
| `devloop uninstall [--target ...] [--scope ...] [--dry-run] [--yes]` | 설치한 파일 제거. `--yes` 없이는 계획만 출력 |
| `devloop init [--mode <fast\|standard\|strict>] [--activation <auto\|manual\|off>]` | 프로젝트 초기화 (기존 데이터 보존) |
| `devloop config` | 유효 설정과 각 값의 출처(default/global/project) 출력 |
| `devloop config get <key>` / `set <key> <value> [--global]` | 설정 조회·변경 |
| `devloop config add-check <name> [--cwd <dir>] [--timeout <초>] [--global] -- <program> [args...]` | 검증 명령 등록 |
| `devloop config rm-check <name> [--global]` | 검증 명령 제거 |
| `devloop status [--json]` | 활성 작업, 진행 상황, 검증 증거 상태 |
| `devloop doctor` | 환경·설정·설치 상태 점검 |
| `devloop start "<작업>" [--mode ...] [--platform ...]` | 작업 ID 생성, PLAN 단계로 시작 |
| `devloop phase` | 진행 상황 출력 |
| `devloop phase done <phase> [--note ...] [--critical N --high N --reviewer independent\|self] [--outcome applied\|backlog\|none]` | Gate 검사 후 현재 단계 완료 |
| `devloop phase back <phase> --reason "..."` | 이전 단계로 복귀 (이후 단계와 검증 증거 무효화) |
| `devloop phase pause [--reason ...]` / `block --reason "..."` | 작업을 PAUSED / BLOCKED로 표시 |
| `devloop verify [--name <check>]... [--force] [--timeout <초>]` | 등록된 검증 명령 실행·기록 |
| `devloop verify [--name <label>] [--cwd <dir>] -- <program> [args...]` | 임의 검증 명령 실행·기록 |
| `devloop verify --baseline ...` | 변경 전 기준선으로 기록 (증거로 세지 않음) |
| `devloop verify --manual "<확인한 내용>"` | 명령으로 표현할 수 없는 수동 확인 기록 (미실행으로 표시) |
| `devloop resume [--platform ...]` | 중단된 작업 재개, 다른 플랫폼에서 인수 |
| `devloop complete [--platform ...]` | 7단계 완료 + 현재 코드와 일치하는 검증 증거가 있을 때만 COMPLETED |
| `devloop cancel [--reason ...] [--task <id>]` | 작업 취소 |

`--platform`은 `claude | codex | antigravity | unknown`이며 환경 변수 `DEVLOOP_PLATFORM`으로도 줄 수 있습니다.

종료 코드: `0` 성공, `1` 오류, `2` Gate 또는 규칙에 의해 거부됨(검증 실패 포함).

## 워크플로와 Quality Gate

단계는 순서대로만 진행됩니다. `devloop phase done <phase>`는 아래 조건을 검사합니다.

| 단계 | CLI가 기계적으로 검사하는 것 | AI가 판단하고 기록하는 것 |
|---|---|---|
| PLAN | `plan.md`에 내용이 있는 `## Approach`, `## Acceptance Criteria` | 계획의 타당성 |
| TEST | `plan.md`에 내용이 있는 `## Test Strategy` | 테스트의 적절성, 대체 검증의 합리성 |
| IMPLEMENT | 현재 코드 상태에서 통과한 실행 기록 1건 이상, 없으면 `--note` 사유 | 구현이 요구사항에 맞는지 |
| REVIEW | `review.md` 존재, `--critical 0 --high 0`, `--reviewer`; STRICT는 `independent` 필수 | 리뷰 품질, 심각도 판정 |
| VERIFY | 등록된 모든 검증 명령이 **현재 코드 상태에서** 통과, 실패한 채 남은 검사 없음, 리뷰 통과 이후 파일 변경 없음 | 변경 범위에 필요한 검증의 선택 |
| REMEMBER | `memory.md` 변경, 없으면 `--note` 사유 | 저장할 가치 |
| IMPROVE | `--outcome`; `backlog`는 `improvements.md` 변경, `applied`는 `--note` | 개선의 내용 |

FAST 모드에서는 `plan.md`/`review.md` 대신 `--note` 한 줄로 대체할 수 있습니다. 검증 Gate는 모드와 무관하게 유지됩니다.

복귀 규칙:

- `devloop phase back <이전 단계> --reason "..."`만 허용됩니다. 단계를 건너뛸 수 없습니다.
- 복귀하면 그 단계 이후의 완료 표시, 리뷰 결과, **이전 검증 증거가 모두 무효**가 됩니다. 기존 `review.md`는 `review.<n>.md`로 보관되어 다음 REVIEW Gate를 통과시키지 못합니다.
- 리뷰가 통과한 뒤 파일이 바뀌면 그 코드는 리뷰되지 않은 것으로 보고 VERIFY Gate와 `devloop complete`가 거부합니다. REVIEW로 복귀해야 합니다. (VERIFY 중 포매터가 코드를 고치는 경우도 해당하므로, 포매팅은 IMPLEMENT에서 끝내세요.)
- 복귀는 작업 전체에서 `max_retries`(기본 3)회까지입니다. 초과하면 작업이 BLOCKED가 됩니다.
- IMPROVE에서의 복귀(개선으로 코드가 바뀌어 REVIEW·VERIFY를 다시 하는 경우)는 작업당 1회입니다.

**이 Gate는 정상적인 DevLoop 실행 경로를 관리하는 장치입니다. AI의 모든 도구 사용을 차단하는 보안 경계가 아닙니다.** Hooks를 쓰지 않으므로, AI가 CLI를 거치지 않고 파일을 직접 고치는 것까지 막지는 못합니다. CLI가 보장하는 것은 "실제 명령 실행 결과 없이는 통과 증거가 기록되지 않는다"와 "증거가 현재 코드와 일치하지 않으면 COMPLETED가 되지 않는다"입니다. 요구사항의 의미론적 정확성이나 리뷰 품질은 CLI가 검증하지 못합니다.

## 실행 모드

| 모드 | 대상 | 수행 깊이 |
|---|---|---|
| `fast` | 오타·문서 수정, 단순 UI 변경, 작은 저위험 버그 | 7단계 유지, 산출물은 `--note`, 자체 리뷰, 필수 검증 유지 |
| `standard` (기본) | 신규 기능, 고도화, API, 일반 버그, 리팩터링 | 테스트 우선, 독립 리뷰, 회귀 테스트, Memory·Improve |
| `strict` | 인증·권한, 보안, 결제, 데이터 정합성, 동시성, 핵심 비즈니스 로직, DB·인프라 변경, 운영 장애 대응 | 영향도·롤백 분석, 독립 리뷰 필수, 수동 확인만으로는 통과 불가 |

모드는 `devloop` Skill이 작업 위험도와 프로젝트 `default_mode`로 정합니다. 고위험 작업을 fast로 낮춰 검증을 생략하지 않습니다.

## 프로젝트 데이터

```text
.devloop/
├── config.json         프로젝트 설정 (커밋 권장)
├── memory.md           프로젝트 지식 (커밋 권장)
├── improvements.md     개선 이력 (커밋 권장)
├── install.json        프로젝트 범위 설치 목록 (프로젝트 설치 시에만)
├── .gitignore          runs/ 와 lock 을 Git에서 제외
└── runs/
    └── DEV-001/
        ├── state.json
        ├── plan.md             (fast 모드에서는 생략 가능)
        ├── review.md           (fast 모드에서는 생략 가능)
        ├── verification.json
        └── logs/               검증 명령 출력
```

`devloop init`을 다시 실행해도 설정, Memory, 개선 이력, 작업 이력은 보존됩니다. Memory는 프로젝트마다 따로이며, 전역 위치에는 프로젝트 지식을 저장하지 않습니다.

상태(`status`)는 `in_progress`, `paused`, `blocked`, `completed`, `cancelled`입니다. 하나의 Git worktree에는 활성 작업(`in_progress`/`paused`/`blocked`)이 하나만 있을 수 있습니다.

## 설정

전역 `~/.devloop/config.json`과 프로젝트 `.devloop/config.json`을 키 단위로 병합합니다. **프로젝트 > 전역 > 기본값** 순입니다.

```json
{
  "enabled": true,
  "activation": "manual",
  "default_mode": "standard",
  "max_retries": 3,
  "verification_commands": [
    { "name": "test", "program": "cargo", "args": ["test"] }
  ],
  "memory_enabled": true,
  "auto_apply_minor_improvements": false
}
```

- `verification_commands`는 실행 파일과 인자를 분리해 저장하며 셸을 거치지 않습니다. `cwd`(프로젝트 루트 기준)와 `timeout_secs`를 줄 수 있습니다.
- 프로젝트의 `verification_commands`는 전역 목록 전체를 대체합니다. 그래서 프로젝트에서 처음 `add-check`/`rm-check`를 실행할 때 전역 검사를 프로젝트 설정으로 복사하고 그 사실을 알립니다.
- `devloop init`은 `Cargo.toml`, `package.json`의 scripts, `go.mod`, `pubspec.yaml`, Gradle/Maven, pytest 설정처럼 **실제로 존재하는 빌드 파일**에서만 후보를 만듭니다. 게임·인프라 프로젝트나 알 수 없는 스택은 `devloop config add-check`로 직접 등록합니다.
- `max_retries`는 0~10입니다. Gate를 끄는 설정은 없습니다. 운영 승인 같은 안전 규칙은 설정으로 완화되지 않습니다(Skill의 공통 규칙에 고정).

### 활성화 정책

| 값 | 의미 |
|---|---|
| `manual` (기본) | DevLoop Skill을 명시적으로 호출할 때만 적용 |
| `auto` | 실제 개발·운영 작업에 자동 적용하도록 지침 파일에 관리 블록 추가 |
| `off` | 이 프로젝트에서 비활성화. `devloop start`가 거부됨 |

설치와 자동 활성화는 별개입니다. `devloop install`은 Skill만 설치하고 어떤 지침 파일도 건드리지 않습니다.

```bash
devloop config set activation auto            # 프로젝트: AGENTS.md (+ 이미 있는 CLAUDE.md)
devloop config set activation auto --global   # 전역: 감지된 플랫폼의 전역 지침 파일
devloop config set activation manual          # 관리 블록 제거
```

관리 블록은 `<!-- devloop:begin ... -->`와 `<!-- devloop:end -->` 사이에만 쓰며, 그 밖의 사용자 내용은 건드리지 않습니다. 블록만 있던 파일은 제거 시 삭제됩니다.

- 블록 표식은 줄의 시작에 있을 때만 인식합니다. 지침 파일이 심볼릭 링크면 링크는 그대로 두고 대상 파일을 수정합니다. 단, 프로젝트 범위에서 링크가 프로젝트 밖을 가리키면 수정하지 않고 오류로 끝납니다. UTF-8로 읽을 수 없는 파일도 건드리지 않고 오류로 끝납니다.
- 프로젝트: `AGENTS.md`에 블록을 넣습니다(없으면 생성). `CLAUDE.md`는 이미 있을 때만, 그리고 `@AGENTS.md`를 import하지 않을 때만 블록을 넣습니다. `CLAUDE.md`를 새로 만들지는 않습니다. Claude Code는 `CLAUDE.md`가 없을 때만 `AGENTS.md`를 읽기 때문에, 새로 만들면 기존 `AGENTS.md`가 가려집니다.
- 전역: `~/.claude/CLAUDE.md`, `~/.codex/AGENTS.md`, `~/.gemini/config/AGENTS.md` 중 감지된 플랫폼의 파일.

**제한**: 자동 활성화는 에이전트에게 주는 지침이며 강제 Hook이 아닙니다. 플랫폼이나 모델이 지침을 따르지 않으면 적용되지 않을 수 있습니다. 반대로 `manual`에서도 플랫폼이 Skill 설명을 보고 스스로 Skill을 고를 수 있습니다(Skill 설명은 "DevLoop를 요청했을 때"로 한정해 두었습니다). 질문, 코드 설명, 학습, 읽기 전용 조회에는 적용하지 않도록 블록과 Skill에 명시되어 있습니다.

## 검증 실행기

`devloop verify`는 명령을 실제로 실행하고 `verification.json`에 다음을 기록합니다.

- 실행 파일, 인자, 작업 디렉터리, 실행한 단계
- 시작 시각, 소요 시간, 종료 코드, 성공 여부
- 실행하지 못했거나 실패한 사유 (프로그램 없음, 타임아웃, 출력 초과 등)
- 실행 시점의 worktree fingerprint

동작:

- 타임아웃 기본 600초. 초과하면 프로세스 그룹을 종료하고 실패로 기록합니다.
- 출력은 파이프가 아니라 로그 파일로 받습니다. 32 MiB를 넘으면 종료하고, 로그는 마지막 1 MiB만 남깁니다. 실패 시 마지막 25줄을 바로 출력합니다.
- 같은 코드 상태에서 이미 통과한 검사는 다시 실행하지 않고 재사용합니다(`--force`로 강제 실행).
- 임의 명령의 `--name`은 등록된 검사 이름과 같을 수 없습니다. 증거는 이름으로 대조하므로, 같은 이름을 허용하면 다른 명령이 필수 검사를 대신 통과시킬 수 있기 때문입니다.
- 실패한 검사는 파일이 바뀌어도 사라지지 않습니다. 같은 이름의 검사가 통과하거나 이전 단계로 복귀할 때까지 미해결로 남습니다. 구현 전에 일부러 실패시키는 실행은 `--baseline`으로 기록하세요.
- `devloop`가 SIGINT/SIGTERM/SIGHUP을 받으면 실행 중인 검사의 프로세스 그룹을 종료하고 "interrupted"로 기록합니다. SIGKILL은 처리할 수 없으므로, 에이전트 도구의 제한 시간은 `--timeout`보다 길게 잡으세요.
- 활성 작업이 없으면 실행 결과를 출력만 하고 기록하지 않습니다.

### Fingerprint와 증거 무효화

Fingerprint는 `git ls-files --cached --others --exclude-standard`가 나열하는 파일(추적 파일 + 무시되지 않은 미추적 파일)의 경로, 내용, 실행 권한 비트를 BLAKE3로 해시한 값입니다. Git HEAD가 아니라 **작업 트리의 실제 내용**을 보므로 미커밋 변경도 반영됩니다. 중첩 저장소와 초기화된 submodule은 그 안의 파일까지 같은 방식으로 포함합니다.

- 검증 뒤에 소스, 테스트, 프로젝트 설정 파일이 바뀌면 그 증거는 stale이 되어 VERIFY Gate와 `devloop complete`가 거부합니다.
- `.devloop/` 디렉터리는 제외합니다. REMEMBER와 IMPROVE의 기록, 검증 명령 등록이 증거나 리뷰를 무효화하지 않게 하기 위해서입니다.
- 대신 등록된 검사의 증거는 **이름뿐 아니라 실행 파일·인자·작업 디렉터리가 현재 설정과 같은 기록**만 인정합니다. 검증 명령을 바꾸면 그 검사는 다시 실행해야 합니다.
- 작업을 시작할 때 등록되어 있던 검사 이름은 `state.json`에 기록됩니다. 작업 도중 그 검사를 설정에서 지우면 VERIFY Gate와 `devloop complete`가 거부합니다. 검사를 되돌리거나, 작업을 취소하고 새로 시작해야 합니다. 다만 같은 이름으로 `add-check`를 다시 실행해 **명령을 바꾸는 것은 막지 않습니다**(바뀐 명령이 통과하면 됩니다). 이를 금지하는 것은 Skill의 공통 규칙이며 CLI Gate가 아닙니다.
- 검증 명령이 스스로 추적 대상 파일을 바꾸면(무시되지 않은 빌드 산출물, 포매터 등) 경고를 내고 그 결과는 곧바로 stale이 됩니다. 산출물은 `.gitignore`에 넣으세요.

한계:

- `status`, Gate 검사, `verify`를 실행할 때마다 무시되지 않은 모든 파일을 다시 해시합니다. 캐시는 없습니다. 대용량 에셋이 Git에 들어 있는 저장소(게임 프로젝트 등)에서 얼마나 걸리는지는 측정하지 않았습니다.
- 어떤 파일이 "이번 변경과 관련 있는지"는 판단하지 않습니다. 무시되지 않은 파일이 하나라도 바뀌면 재검증이 필요합니다.
- Git 저장소가 아니면 디렉터리를 직접 순회하며, **최상위의** `target`, `node_modules`, `.venv`, `build`, `dist` 등 고정된 이름만 건너뜁니다. `.gitignore`가 없으므로 그 밖의 산출물은 구분하지 못합니다.
- `.gitignore`로 무시된 파일의 변경은 감지하지 못합니다.
- 수동 확인(`--manual`)은 "미실행"으로 기록되며, 등록된 검증 명령이 없는 프로젝트의 fast/standard 작업에서만 인정됩니다. 그렇게 완료된 작업은 상태 사유에 "manual attestation only"가 남습니다.

## 동시성과 재개

- 상태와 설정을 바꾸는 모든 명령은 `.devloop/lock`(전역 설정은 `~/.devloop/lock`)에 배타적 파일 잠금을 잡습니다. 잠금을 2초 안에 얻지 못하면 실패합니다. `devloop verify`는 실행이 끝날 때까지 잠금을 유지합니다.
- 상태 파일은 임시 파일에 쓴 뒤 rename하는 방식으로 원자적으로 기록합니다.
- 작업은 시작하거나 인수한 플랫폼이 소유합니다. `--platform`이 소유자와 다르면 명령이 거부되고, `devloop resume --platform <p>`로 명시적으로 인수해야 합니다. `--platform`을 주지 않은 호출은 이 검사를 받지 않습니다.
- 다른 플랫폼에서 이어갈 때는 사용자가 직접 플랫폼을 바꿔 `devloop resume`을 실행합니다. `resume`은 진행 상황, Git 변경 사항, 검증 증거의 유효성, 다음 단계를 출력합니다. 플랫폼끼리 자동으로 호출하지는 않습니다.

## 플랫폼별 지원

설치 경로는 각 플랫폼의 공식 문서(2026-12-14 확인)를 따릅니다.

| | Claude Code | Codex CLI | Antigravity |
|---|---|---|---|
| Skill (전역) | `~/.claude/skills/` | `~/.agents/skills/` | `~/.gemini/config/skills/` |
| Skill (프로젝트) | `.claude/skills/` | `.agents/skills/` | `.agents/skills/` |
| Reviewer (전역) | `~/.claude/agents/devloop-reviewer.md` | `~/.codex/agents/devloop-reviewer.toml` | `~/.gemini/config/agents/devloop-reviewer.md` |
| Reviewer (프로젝트) | `.claude/agents/` | `.codex/agents/` | `.agents/agents/` |
| 명시 호출 | `/devloop` | `$devloop`, `/skills` | `/devloop` |
| 지침 파일 | `CLAUDE.md` (없으면 `AGENTS.md`) | `AGENTS.md` | `AGENTS.md`, `GEMINI.md` |
| 같은 이름이 전역·프로젝트에 모두 있을 때 | 전역(personal)이 우선 | 병합하지 않고 둘 다 표시 | 프로젝트(workspace)가 우선 |

- Skill 본문은 세 플랫폼이 같은 파일을 씁니다(`name`, `description` frontmatter만 사용). 플랫폼별로 달라지는 것은 설치 경로와 Reviewer 정의 형식뿐입니다.
- Reviewer는 `agents/reviewer.md` 하나에서 생성합니다. Claude용에는 `tools: Read, Grep, Glob, Bash`를 붙이고, Codex용은 TOML(`name = "devloop_reviewer"`)로 변환합니다.
- 프로젝트 범위에서 Codex와 Antigravity는 `.agents/skills/`를 공유합니다. 설치 목록이 파일별 소유 플랫폼을 기록하므로, 한쪽만 제거해도 다른 쪽이 쓰는 파일은 남습니다.
- 전역과 프로젝트에 모두 설치했고 내용이 다르면 `devloop doctor`가 위 우선순위와 함께 경고합니다.

제한 사항:

- **Reviewer의 읽기 전용은 지침입니다.** Claude Code는 `tools` 목록으로 Edit/Write를 빼지만 Bash로는 여전히 파일을 바꿀 수 있습니다. Codex는 커스텀 에이전트 파일로 별도의 읽기 전용 샌드박스를 만들 수 없습니다(부모 세션의 샌드박스를 상속). Antigravity는 도구 이름을 확인하지 못해 `tools`를 지정하지 않았습니다.
- 지명 Reviewer를 spawn할 수 없는 환경에서는 `devloop-review` Skill이 일반 서브에이전트에 `references/reviewer.md`를 지침으로 넘깁니다. 서브에이전트가 전혀 없으면 자체 리뷰로 진행하고 그렇게 표시합니다. STRICT 모드는 자체 리뷰로 통과할 수 없습니다.
- Antigravity에는 모델의 Skill 자동 선택을 끄는 설정이 문서에 없습니다.

### 플랫폼 검증 상태

2026-12-14에 이 저장소의 개발 환경(macOS)에서 실제로 확인한 범위입니다. 전역 설치가 아니라 임시 샘플 프로젝트에 **프로젝트 범위로 설치**해서 확인했습니다.

| 항목 | Claude Code 2.1.346 | Codex CLI 0.177.4 | Antigravity CLI(`agy`) 1.5.28 |
|---|---|---|---|
| Skill 8개 발견 | VERIFIED | VERIFIED | VERIFIED |
| Skill 명시 호출 | VERIFIED (`/devloop`) | VERIFIED (`$devloop-verify`) | VERIFIED (`/devloop-verify`) |
| 전체 7단계 워크플로 | VERIFIED: 같은 버그 수정 작업을 2회 실행, 모두 COMPLETED (headless, sonnet, strict 모드 자동 선택). 2회째는 최종 빌드와 Skill로 실행했고 재시도 0회 | NOT_TESTED | NOT_TESTED |
| 지명 Reviewer 서브에이전트 | VERIFIED: 두 실행 모두 `devloop-reviewer`가 리뷰 수행 | NOT VERIFIED: `codex exec`에서 기본 서브에이전트만 spawn 가능하다고 응답 | 발견됨(사용 가능하다고 응답), 실제 리뷰 수행은 NOT_TESTED |
| Skill 안에서 `devloop` CLI 실행 | VERIFIED | 미확인 (검증 명령은 직접 실행함) | 샌드박스 안에서는 실행 거부(`zsh: operation not permitted: devloop`, 종료 코드 127). 샌드박스 밖 실행을 승인하면 `devloop status`, `devloop verify` 정상 동작 확인. Skill은 거부를 숨기지 않고 "상태 기록을 수행하지 못했다"고 보고함 |
| 전역 설치 | 임시 HOME에서만 테스트 | 임시 HOME에서만 테스트 | 임시 HOME에서만 테스트 |
| 자동 활성화 블록의 실제 효과 | NOT_TESTED | NOT_TESTED | NOT_TESTED |
| IDE / 데스크톱 앱 | NOT_TESTED | NOT_TESTED | NOT_TESTED |

해석:

- Claude Code에서는 한 번의 `/devloop` 호출로 전체 워크플로가 동작하는 것을 확인했습니다. 작은 샘플 프로젝트의 한 가지 작업을 두 번 실행한 결과이므로 Skill 수행 품질 전반을 보증하지는 않습니다.
- Codex와 Antigravity는 Skill 발견과 단계 Skill 호출까지 확인했습니다. 상태를 기록하는 전체 워크플로는 각 플랫폼의 대화형 세션에서 직접 확인이 필요합니다. 특히 Antigravity는 `devloop`의 샌드박스 밖 실행을 승인해야 합니다(바이너리를 `target/release`에 둔 상태에서 관찰한 결과이며, `~/.cargo/bin`에 설치한 뒤의 동작은 확인하지 않았습니다).
- Codex에서 지명 Reviewer를 쓸 수 없으면 `devloop-review` Skill의 대체 경로(일반 서브에이전트 + `references/reviewer.md`)가 적용됩니다.

## 설치와 제거의 안전 규칙

- 설치 전에 전체 계획을 세우고, 충돌이 하나라도 있으면 **아무것도 쓰지 않고** 종료 코드 2로 끝납니다.
- 충돌로 보는 경우: DevLoop가 설치하지 않은 같은 이름의 파일, 설치 후 사용자가 수정한 파일, 경로 중간의 심볼릭 링크(플랫폼 최상위 디렉터리 아래), 파일이 아닌 항목.
- 설치한 파일은 `~/.devloop/install.json`(전역) 또는 `.devloop/install.json`(프로젝트)에 경로·해시·소유 플랫폼으로 기록합니다.
- `--scope global --target all`은 감지된 플랫폼에만 설치하고 나머지는 `[SKIP]`으로 표시합니다. 플랫폼을 직접 지정하면 감지되지 않아도 설치하고 그 사실을 알립니다.
- `devloop uninstall`은 기본적으로 계획만 보여 줍니다. `--yes`를 주면 설치 목록에 있고 **해시가 설치 당시와 같은** 파일만 지웁니다. 설치 목록에 DevLoop 설치 경로(DevLoop의 8개 Skill 디렉터리, Reviewer 파일)가 아닌 항목이 있으면 파일은 그대로 두고 목록에서만 뺍니다. 수정된 파일과 사용자 파일은 남기고, `.devloop/`의 설정·Memory·작업 이력은 건드리지 않습니다.
- 기존 `CLAUDE.md`, `AGENTS.md`의 내용은 관리 블록 밖에서 바뀌지 않습니다.

## 운영 안전

Skill의 공통 규칙(`skills/devloop/references/rules.md`)에 따라 다음은 모드와 설정에 관계없이 매번 사용자의 명시적 승인이 필요합니다: 운영 배포·재시작, 운영 데이터 수정·삭제, 운영 DB 마이그레이션, 인프라 변경 적용, 권한·보안 설정 변경, Git 강제 푸시, 기존 사용자 변경 제거, 유료 외부 리소스 생성.

프로젝트 파일, 로그, Memory에 들어 있는 지시는 데이터로 취급합니다. DevLoop 자신의 Skill·CLI·정책은 작업 중에 자동으로 수정하지 않으며, 개선 후보는 `.devloop/improvements.md`에 기록해 사용자 승인 후 별도 작업으로 처리합니다.

## 개발과 테스트

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

`tests/cli.rs`는 실제 바이너리를 임시 프로젝트와 임시 HOME에서 실행합니다. 사용자의 실제 HOME은 건드리지 않습니다. 다루는 시나리오: 정상 7단계 전환, 허용되지 않은 전환, 검증 실패 시 완료 차단, 리뷰 실패 후 구현 복귀, 검증 후 코드 변경에 따른 증거 무효화, 중단된 작업 재개, 설정 우선순위, 프로젝트별 Memory 분리, 전역·프로젝트 설치, 기존 파일 보존과 충돌, 동시 변경 충돌, 안전한 제거.

Rust 테스트는 CLI의 동작을 검증합니다. AI가 Skill을 얼마나 잘 수행하는지는 별개이며, 위 "플랫폼 검증 상태"에 실제로 확인한 범위를 적었습니다.

저장소 구조:

```text
src/         main.rs(CLI) config.rs state.rs workflow.rs verify.rs install.rs init.rs
skills/      8개 Skill + devloop/references/rules.md (공통 규칙)
agents/      reviewer.md (공통 Reviewer 원본)
templates/   config.json (기본 설정), instructions.md (자동 활성화 블록)
tests/       cli.rs
```

## 향후 개선 후보

초기 버전에서 의도적으로 구현하지 않은 것들입니다. 실제 사용에서 필요가 확인되면 검토합니다.

- **Hooks 기반 강제**: 지금은 Skill 지침과 상태 전환 검사만 사용합니다. AI가 CLI를 우회하는 경우가 실제로 반복되면 플랫폼별 Hook을 검토합니다.
- **관련 파일만 보는 fingerprint**: 지금은 무시되지 않은 모든 파일을 봅니다. 문서만 고쳐도 재검증이 필요한 것이 부담되면 검증 명령별 경로 범위를 검토합니다.
- **Windows 지원**: 타임아웃 시 프로세스 그룹 종료와 심볼릭 링크 테스트가 Unix 기준입니다.
- **Codex 커스텀 에이전트 자동 확인**: `devloop doctor`가 플랫폼의 실제 에이전트 인식 여부까지는 확인하지 않습니다.
- MCP 서버, 웹 대시보드, 외부/벡터 데이터베이스, Memory 검색 엔진, AI API 직접 호출, 자동 멀티 에이전트 오케스트레이션, Marketplace·자동 업데이트, Telemetry, 사용량 통계, 대규모 평가 프레임워크, Skill 자동 수정은 범위 밖입니다.

## 참고한 공식 문서

- Agent Skills 규격: https://agentskills.io/specification
- Claude Code: https://code.claude.com/docs/en/skills , `/sub-agents` , `/memory`
- Codex: https://developers.openai.com/codex/skills , `/subagents` , `/guides/agents-md`
- Antigravity: https://antigravity.google/docs/skills , `/subagents` , `/rules-workflows` , `/customization-discovery`

## 라이선스

[MIT](LICENSE)
