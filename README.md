# actlog — 액추에이터 로그 진단

로봇 관절 액추에이터 CSV 로그(위치·속도·전류·온도, 선택적으로 명령 위치)를 끌어다 놓으면 **관절마다**
**정상 / 주의 / 문제** 판정과 이유 한 줄, 조치 한 줄, 그리고 감지된 이벤트로 바로 이동하는 타임라인을 보여주는
웹 앱입니다. Rust → WebAssembly로 만들었고 **모든 처리가 브라우저 안에서** 이뤄집니다. 파일은 기기를 떠나지 않고,
네트워크 요청·추적기·외부 폰트가 없습니다.

![actlog: 샘플 로그 분석 화면 — 관절 카드와 ankle_roll 스톨 구간 타임라인](docs/screenshot.png)

> 규칙 기반 로그 점검 도우미예요. 임계값은 출발점이니 실제 액추에이터 사양에 맞게 바꾸세요.
> 인증된 진단 도구가 아니며, 결과는 점검할 곳을 좁혀 주는 용도입니다.

## 사용법 (3단계)

1. 페이지를 열면 결함을 일부러 넣은 **샘플 로그**가 먼저 분석됩니다. 내 CSV는 끌어다 놓거나 「불러오기 → 파일 선택」.
2. 「불러오기」의 열 매핑, 「설정」의 단위(시간 s/ms/µs, 위치 rad/deg)·전류 한계·온도 한계·백래시 허용값을 확인합니다.
3. 관절 카드를 눌러 타임라인을 보고, 「이벤트」 목록에서 항목을 누르면 그 구간으로 확대됩니다.
   「비교」에서 튜닝 전 로그를 A로 고정하고 새 로그와 비교할 수 있고, 결과 CSV 내보내기·보고서 복사가 됩니다.

타임라인: 드래그 이동, 휠/핀치 확대, 더블클릭 초기화. 위쪽 색 막대가 이벤트입니다.

## CSV 형식

구분자(`,` `;` 탭) 자동 인식, `#`로 시작하는 줄은 주석, 첫 줄은 헤더. `;` 파일은 소수점 쉼표(`1,5`)도 읽습니다.
빈 칸·`nan`은 결측(NaN)으로 셉니다. 숫자가 아닌 칸은 `12행: 숫자가 아니에요 'abc'`처럼 줄 번호와 함께 알려 줍니다.

**long** (행마다 관절 하나):

```
# time in seconds, angles in rad
time,joint,pos,vel,cur,temp,cmd_pos
0.000,knee,0.5236,0.0000,4.10,36.0,0.5236
0.000,hip_pitch,0.1745,0.0000,1.20,38.0,0.1745
0.004,knee,0.5301,1.6200,4.25,36.0,0.5320
```

**wide** (관절별 열, 이름은 접두사):

```
timestamp_ms;knee_q;knee_dq;knee_iq;knee_temp;knee_q_des;hip_pos;hip_vel;hip_cur;hip_temp
0;30,0;0,0;4,1;36,0;30,0;10,0;0,0;1,2;38,0
4;30,4;93,0;4,3;36,0;30,6;10,1;25,0;1,2;38,0
```

헤더 동의어(대소문자 무시): `t/time/timestamp`(+`_s/_ms/_us` 접미사는 시간 단위), `pos/position/q/angle`,
`vel/velocity/dq/speed`, `cur/current/i/iq/torque_current`, `temp/temperature/winding_temp`,
`cmd/cmd_pos/target/q_des/ref`. 관절 이름 열: `joint/name/motor/actuator/id`. `cmd_cur`는 무시합니다.
없는 열은 그 열이 필요한 검사만 「데이터 없음(–)」으로 표시됩니다.

시간 단위 자동 판정: 중앙 샘플 간격 < 0.5 → s, < 500 → ms, 그 외 µs (설정에서 변경 가능).
위치 단위 자동 판정: |값| 최대가 2π 이하면 rad, 아니면 deg. 속도는 위치 단위/초로 봅니다.

## 검사 규칙과 임계값

| 검사 | 규칙 | 판정 |
|---|---|---|
| 전류 포화 | \|i\| ≥ 0.97·I_lim 이 30 ms 이상 연속이면 이벤트. 횟수·최장·시간 비율 | 이벤트 있음: 주의, 시간 비율 > 2 % 또는 최장 > 300 ms: 문제 |
| 추종 오차 | e = cmd − pos, RMS·최대 \|e\|. \|e\| > e_thr(기본 3°)가 50 ms 이상이면 이벤트 | 이벤트 있음: 주의, 최대 > 2·e_thr: 문제 |
| 과열 | T_max ≥ T_lim(기본 80 °C) → 문제. 아니면 마지막 20 % 구간 선형 회귀 T = a + b·t, b > 1e-4 °C/s 일 때 남은 시간 = (T_lim − T_fit(끝)) / b | 남은 시간 < 10분: 주의 |
| 백래시 | 명령 반전(히스테리시스 0.5°)마다, 위치가 새 방향으로 0.1° 움직인 순간의 (명령 이동량 − 위치 이동량). 반전 3회 이상의 중앙값 = 데드밴드 | > 허용(기본 1°): 주의, > 2·허용: 문제 |
| 스톨 | \|i\| > 0.6·I_lim, \|vel\| < 1 °/s, 그리고 (\|d cmd/dt\| > 5 °/s 또는 \|e\| > e_thr) 가 200 ms 이상 | 이벤트 있음: 문제 |
| 데이터 품질 | 간격 > 3 × 중앙 간격 = 공백(누락 개수 = round(간격/중앙) − 1), 시간 역전, NaN 개수 | 역전 있음 또는 누락·NaN > 1 %: 주의 |

- I_lim 기본값 = 관측된 \|전류\| 최대를 1 A 단위로 올림 (실제 드라이버 한계를 넣는 것을 권장).
- 관절 판정 = 검사 중 가장 나쁜 것. 같은 등급이면 스톨 > 포화 > 과열 > 추종 > 백래시 > 데이터 순으로 대표 이유를 고릅니다.
- 전체 판정 = **전부 정상 / 주의 필요 / 문제 있음**, 이유는 가장 나쁜 관절의 대표 항목.
- 조치 문구: 포화 → 게인·가속도 낮추기 또는 감속비/모터 상향, 추종 → PD 게인·피드포워드 확인,
  과열 → 듀티 줄이기·냉각·전류 제한, 백래시 → 기어 백래시 점검·예압, 반전 시 보상,
  스톨 → 기구 걸림·브레이크·케이블 간섭 확인, 데이터 → 로거 샘플링·시간 동기 확인.

## 한계

- 규칙과 임계값은 단순한 출발점입니다. 모터·감속기·제어기 사양과 다르면 결과도 틀립니다.
- 백래시는 명령 위치 열이 있어야 추정합니다(속도만으로는 추정하지 않음).
- 샘플 로그는 고정 시드로 생성한 합성 데이터입니다(6관절 다리, 20 s, 250 Hz, 보행 + 스쿼트):
  knee 포화·추종 오차, hip_pitch 온도 상승, ankle_pitch 약 1.5° 데드밴드, ankle_roll 약 1 s 스톨, hip_yaw·hip_roll 정상.

## 빌드

Rust stable, `wasm32-unknown-unknown` 타깃, Trunk 0.22.

```
cargo test
trunk build --release
bash tools/privacy_check.sh
```

`crates/al_core`는 의존성 없는 순수 로직(파싱·검사·문구·샘플)이고, `crates/al_web`은 wasm-bindgen + web-sys
캔버스 UI입니다. `index.html`의 CSP는 Trunk 부트 스크립트를 해시로만 허용합니다(`Trunk.toml`의 `filehash = false`로
고정). Trunk 버전이나 `public_url`을 바꾸면 `dist/index.html`의 인라인 모듈 스크립트 sha256을 다시 계산해 넣으세요.
자동 점검용 훅: `window.__actlog_probe("joint:knee" | "timeline" | "event0")`은 요소 중심 화면 좌표 JSON을 돌려줍니다.

## 라이선스

MIT — LICENSE 참고.

---

# actlog — actuator log check (English)

Drop a CSV log of robot joint actuators (position, velocity, current, temperature, optionally commanded
position) and get, **per joint**, a verdict **OK / Caution / Problem** with one plain reason, one fix and a
timeline that jumps to each detected event. Built in Rust → WebAssembly; **everything runs in your browser**.
Files never leave the device; there are no network requests, trackers or external fonts.

> A rule-based log screening helper, not a certified diagnostic tool. Thresholds are starting points;
> adjust them to your actuator's spec.

## How to use

1. The page opens with a **synthetic sample log** that has faults injected. Drop your own CSV or use Load → Choose file.
2. Check the column mapping (Load tab) and units / limits (Settings tab: time unit, rad/deg, current limit per
   joint, temperature limit, backlash tolerance, tracking threshold).
3. Click a joint card to see its timeline; click an event in the Events tab to zoom to it. Pin a log as A in the
   Compare tab to compare before/after a change. Export findings as CSV or copy a plain-text report.

Timeline: drag to pan, wheel/pinch to zoom, double-click to reset.

## CSV format

Delimiter auto-detected (`,` `;` tab), `#` lines are comments, a header row is required. Two layouts, shown
in the Korean section above: **long** (`time, joint, pos, vel, cur, temp[, cmd_pos]`, one row per joint sample)
and **wide** (`time, <j>_pos, <j>_vel, <j>_cur, <j>_temp[, <j>_cmd]`, joint names from prefixes). The same
header synonyms apply. Bad cells are reported with their line number. Missing columns only disable the
detectors that need them ("no data").

## Detectors

- **Current saturation**: |i| ≥ 0.97·I_lim for ≥ 30 ms → event. Caution if any; Problem if > 2 % of time or longest > 300 ms.
- **Tracking error**: e = cmd − pos; RMS and max |e|; event while |e| > thr (3°) for ≥ 50 ms. Problem if max > 2·thr.
- **Overheating**: T_max ≥ T_lim (80 °C) → Problem; else linear fit over the last 20 %, projected minutes
  = (T_lim − T_fit(end)) / slope; < 10 min → Caution.
- **Backlash**: at each command reversal, command travel minus position travel when the position has moved
  0.1° the new way; median over ≥ 3 reversals. > tolerance (1°) Caution, > 2× Problem.
- **Stall**: |i| > 0.6·I_lim, |vel| < 1 °/s while |d cmd/dt| > 5 °/s or |e| > thr, for ≥ 200 ms → Problem.
- **Data quality**: gaps > 3× median step, dropped-sample estimate, non-monotonic time, NaN count → Caution.

Default I_lim is the observed |current| max rounded up to a whole ampere; enter your driver's real limit.
Joint verdict = worst detector; ties pick stall > saturation > heat > tracking > backlash > data.

## Build

Rust stable with `wasm32-unknown-unknown` and Trunk 0.22: `cargo test`, `trunk build --release`,
`bash tools/privacy_check.sh`. The CSP in `index.html` allows Trunk's inline boot script by sha256 only;
recompute it if you change the Trunk version or `public_url`.

## License

MIT, see LICENSE.
