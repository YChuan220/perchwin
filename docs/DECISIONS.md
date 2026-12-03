# PerchWin — 決策與進度

## 已定的決策

| 日期 | 決策 | 理由 |
| --- | --- | --- |
| 2026-11 | 用 Tauri 2 + Rust 改寫，不沿用 Perch 的 Swift | Perch 綁 macOS（NSPanel、notch）；Rust 核心可在 Linux CI 測試 |
| 2026-11 | `core/` 純邏輯（對應 Perch 的 PerchCore）、`app/` 是 Windows 外殼 | 核心可單元測試，上游修正好移植 |
| 2026-11 | 同一個 `perchwin.exe` 兼當 hook（`perchwin.exe hook claude <事件>`），走 named pipe `\\.\pipe\perchwin-<使用者>` | 不依賴 sh / curl / Git Bash |
| 2026-11 | 不呼叫模型、不消耗 token | 只聽 hook、讀本機檔案 |
| 2026-11 | 主要支援 Claude app Code 分頁的本機 session；VS Code 終端機只提醒、不攔截 | 終端機的 prompt 不能被代答 |
| 2026-12-02 | 卡片放在工作列右端旁（工作列在上方時：右上角、工作列正下方） | 和 Windows 通知同一個位置 |
| 2026-12-03 | 「離開回來」卡片：預設離開 10 分鐘、只顯示沒看過的變化、簡報/全螢幕時延後 | v0.2.0 |
| 2026-12-03 | 面板直接貼齊「工作列 × 螢幕邊緣」的角落，卡片從那道縫斜斜滑出、結束時縮回角落；沒有卡片時視窗完全隱藏 | 不再佔用螢幕；像從角落吐出來，而不是掉下來 |
| 2026-12-03 | 面板的顯示 / 隱藏都直接走 Win32 `ShowWindow` | Tauri 沒看到我們用 Win32 顯示，它的 `hide()` 會當作已經隱藏而不做事 |
| 2026-12-03 | 問題卡片加「Other…」可打字作答（選項 A）：只有按下 Other 或點輸入框後，面板才暫時拿掉 `WS_EX_NOACTIVATE` 拿鍵盤；送出、Esc、點別處就還回去（`SetForegroundWindow` 回原視窗） | 想在卡片上簡答，但維持「不主動搶焦點」 |
| 2026-12-03 | 打字作答走獨立的 `Hub::answer_text`，不和 `answer` 共用 `choice` | 打「deny」或「allow」要被當成答案文字，不能變成拒絕 / 允許 |
| 2026-12-03 | 打字答案先 trim；空白回 `Empty`，超過 2000 字元（以字元數計，不是位元組）回 `TooLong`，不偷偷截斷 | 截斷會無聲地弄丟使用者的內容 |
| 2026-12-03 | 點別處只還鍵盤、保留已打的字；只有 Esc 才清掉 | 切去別的視窗複製東西時，不會弄丟草稿 |
| 2026-12-03 | 中文等輸入法選字時按 Enter 不送出（`isComposing`） | 中文使用者用 Enter 選字 |
| 2026-12-03 | 「Always allow」沿用 Claude Code 自己的規則：讀 PermissionRequest hook 的 `permission_suggestions`，回覆時放進 `decision.updatedPermissions`，由 Claude Code 寫進它指定的設定檔；PerchWin 自己不寫 settings 檔 | 和 app 裡「Yes, and don't ask again」完全同一條規則、同一個位置；不用自己猜規則語法，也不會和使用者的設定檔互相覆蓋（依據：code.claude.com/docs/en/hooks 的 PermissionRequest 章節） |
| 2026-12-03 | 只轉交 `addRules` + `allow`、目的地限 `session` / `localSettings` / `projectSettings` / `userSettings`；絕不轉交 `setMode`（可能是 `bypassPermissions`）、`addDirectories`、deny/ask 規則；整個 shell 的規則（`Bash`、`Bash(*)`、`Bash(:*)`）一律拒絕；只重建 `toolName` / `ruleContent` 欄位；一張卡片只用一個目的地 | 卡片按得很快，過寬的規則一按就放行所有指令；只允許「放行某一類指令」這種可以預覽、可以撤銷的變更 |
| 2026-12-03 | 規則與存放位置在按下前就顯示在卡片上；每次 Always allow 都寫進 log（`always allowed from the card: <規則> (<目的地>)`） | 按之前看得到放行了什麼，之後也查得到、能撤銷 |
| 2026-12-03 | 三個 branch（`feat/corner-card` v0.2.1、`feat/card-text-answer` v0.3.0、`feat/always-allow`）合併時才決定發佈版本號；`feat/always-allow` 保持 0.2.1 | 三個 branch 平行開發，各自 bump 會互相衝突 |
| 2026-12-03 | 三個 branch 依序合併進新的 `feat/stacked-cards`（corner-card → text-answer → always-allow），原 branch 不動；合併後的版本為 **v0.4.0** | 堆疊卡片要大改 `ui/`，三個 branch 都改過同樣的檔案，先合併才不會留一堆衝突（使用者選擇） |
| 2026-12-03 | 同時有 2 個以上等你同意的請求時，卡片像 Apple Wallet 一樣疊起來：最前面一張完整、可作答，後面露出 8px 邊緣；已完成的卡片不進堆疊，放在堆疊下方 | 多個 session 同時要你同意時不再拉成一長條；只有「等你」的才需要排隊 |
| 2026-12-03 | 滑過堆疊會展開成標籤（每張 38px、只顯示標題列），點一下就換到最前面；後面的卡片按鈕一律不能按 | 先看清楚是哪個 session，再在最前面那張作答，不會誤按到後面的卡片 |
| 2026-12-03 | 「+N ▾」全部展開：最高為螢幕的 1/2（含面板留白），超過就捲動；底部的 blur 只用來提示下面還有，捲到底就消失 | 使用者選擇：blur 只提示、上限放到 1/2。1/3 在 1080p、125% 下只放得下約一張半 |
| 2026-12-03 | 正在打字的卡片永遠留在最前面；你換到最前面的卡片在新快照中保持不動；卡片收起後下次從收合狀態、第一張開始 | 新請求進來不能把你正在處理的卡片擠走 |
| 2026-12-03 | 圓角與間距統一一條規則：內層圓角 = 外層圓角 − 兩者之間的距離（同圓心），每一層的內距四邊相等，卡片之間的距離 = 卡片到外框的距離。數值：外框 24 / 內距 8 → 卡片 16 / 內距 10 → 按鈕、程式碼框、輸入框 6；全部寫成 `style.css` 的 `--r-panel`、`--pad-panel`、`--r-card`、`--pad-card`、`--r-control`、`--space` | 舊的 18 / 10 / 12 圓心不同，角落的外框比側邊粗，看起來像拼湊的；用公式推導，以後改一個數字其他跟著對。瀏覽器測試 R1 會檢查這條規則 |
| 2026-12-03 | 堆疊改成 Wallet 式的一疊：依時間排序、最新的在最上面（不照 hub 的「等最久的優先」）；後面最多露出 4 層，邊緣 12 / 9 / 7 / 5px 一層比一層窄、卡片每層縮 3.5%，越近的顏色越亮；第 5 層之後藏在第 4 層後面 | 使用者提供參考圖：卡片依時間往上疊。邊緣遞減看起來像從上方俯看桌上的一疊卡片 |
| 2026-12-03 | 新請求一律疊到最上面（即使你剛把舊的換到前面）；只有正在打字的卡片不會被蓋過。新卡片沿用「從角落吐出」的進場動畫落到最上面，下面的卡片同時下沉一層（FLIP，Web Animations `composite: 'add'`），原本最上面那張的內容在下沉時淡出 | 和進場動畫同一套語言；下沉讓人看得出「多了一張」，而不是內容被換掉 |
| 2026-12-03 | 重新繪製（30 秒刷新）時堆疊先不套過渡動畫，量好高度後才打開 | 原本每次刷新後面的卡片都會從 120px 長到實際高度，畫面會輕微晃動（測試 S12） |
| 2026-12-03 | 滑鼠移到下方那疊卡片時（不是最上面那張），照參考圖展開：最上面那張往上抬 2px、和那疊拉開 12px；那疊每張露出標題列 34 / 30 / 27 / 25px、每層窄 3%、越下面的蓋在越上面；滑過的那張再浮起 6px，點了換到最上面；展開時最多 5 張 | 使用者要求「完全按照參考圖」：滑到下面的堆疊時，原本的卡片往上、下面展開成一疊。只在滑到那疊時展開，才不會在按最上面那張的按鈕時突然變動 |
| 2026-12-03 | 展開時那疊的每張卡片都和最上面那張一樣大（不再一層比一層窄），每張露出的標題列統一 36px（不再遞減） | 使用者要求一樣大小：左右邊緣對齊、標題不會越往下越小。沒有變窄，遞減的露出高度就不再像透視，只像越擠越緊，所以一起改成等距。收合時的 4 層邊緣仍然一層比一層窄，那是表現深度 |
| 2026-12-03 | 展開時那疊的每張都是完整的卡片，和最上面那張一樣高、一樣寬；每張蓋在上一張上面，只讓上一張露出 36px 的標題列，最下面那張完整露出（內容和其他卡片一樣留白，只有標題） | 使用者指出參考圖的卡片大小都相同，只是由上往下疊而被遮住；先前把每張裁成 44px 的標籤是誤解 |
| 2026-12-03 | 新卡片疊上來時：新卡片不透明、從上方 10px 落下，只有它的文字淡入；原本最上面那張保持原來的高度，文字淡出、再縮進那疊 | 截圖發現按鈕被切到：舊卡片一變成後面的卡片就改成新卡片的高度，按鈕列被截掉；從角落滑入時右側按鈕也會被面板邊緣切掉；整張淡入則會讓新舊兩張的文字疊在一起 |
| 2026-12-03 | Rust `resize` 的高度上限從 640 提高到 2000（只防異常值），實際高度由頁面依螢幕大小限制 | 4K、150% 下螢幕一半就超過 640 |

## 目前版本狀態

- **v0.4.0**（branch `feat/stacked-cards`，合併了下面三個 branch，尚未推送）
  - 堆疊卡片：收合、滑過展開成標籤、點擊換到最前面、「+N ▾」全部展開（1/2 螢幕、捲動、blur 提示）
  - `ui/index.html?s=stack` 有 4 個請求的範例
  - 瀏覽器測試新增 S1–S8；整套 33/33，連跑 3 次
  - 滑到下面那疊時照參考圖展開（最上面抬起、那疊露出標題列、一張比一張窄）；新卡片疊上來時按鈕不再被切到；測試 S13–S15，整套 41/41
  - 堆疊依時間排序、最新在上；4 層遞減邊緣；新卡片從角落落到最上面、其餘下沉；預覽頁按 N 可疊一張新卡片；測試 S9–S12，整套 38/38
  - 圓角改為同圓心（外框 24 → 卡片 16 → 按鈕 6）、內距四邊相等、卡片間距 = 外框內距；全部展開時捲動區底部也是圓角、陰影不再被兩側切斷；預覽頁加 `&fan=1`、`&all=1`，並假設 1080p 螢幕高度；測試 34/34
- **v0.3.0**（branch `feat/card-text-answer`，從 `feat/corner-card` 分出，尚未合併）
  - 問題卡片的「Other…」→ 輸入框 + Send；Enter 送出、Esc 回到選項；送出時答案放進 hook 的 `updatedInput.answers`，和 app 的 Other 格式一樣
  - 新的 Tauri 指令：`answer_text`、`take_keyboard`、`give_back_keyboard`；問題在 app 裡被答掉、卡片收起時，Rust 自己把鍵盤還回去
  - 新卡片快照（30 秒重新整理、其他 session 有變化）不會吃掉正在打的字、焦點和游標位置
- **Always allow**（branch `feat/always-allow`，從 `feat/corner-card` 開出，尚未合併、尚未推送）
  - `core/src/always.rs`：篩選 `permission_suggestions`（7 個單元測試）；`Hub::answer` 只在有可轉交規則時接受 `"always"`（`tests/hub.rs` 新增 5 個測試）
  - 卡片：`Always allow` 按鈕放在 Deny / Allow 左邊，上方一行灰字「Always allow keeps `<規則>` `<範圍>`.」
  - 瀏覽器測試 F12–F14（規則與範圍顯示、送出 `always`、沒有規則時不出現、規則當純文字顯示不當 HTML）；整套 14/14
- **v0.2.1**（branch `feat/corner-card`，尚未合併）
  - 修正：沒有 session 時右上角殘留一條黑色長條（`.card { display: flex }` 蓋過 `[hidden]`，加上 Tauri `hide()` 沒有真的隱藏視窗）
  - 卡片從右上角縫隙滑出（380ms，略帶回彈）、收回（200ms）後才隱藏視窗；工作列在下方時改從右下角
  - `ui/index.html?s=ask`（或 `question` / `done` / `list` / `welcome`，加 `&edge=bottom`）在瀏覽器裡有假的工作列，點空白處可重播動畫
- v0.2.0：離開回來卡片、Where was I、tag 觸發 GitHub Release
- v0.1.x：即時狀態、卡片 Allow / Deny / 選項作答、跳回 session、Ctrl+Alt+P 清單、系統匣

## 實機測試紀錄

- v0.1：卡片 Allow / Deny 有效、位置正確、不搶焦點 ✅
- v0.2.0：沒有 session 時右上角留著一條黑色長條 ❌ → v0.2.1 修正，**待實機確認**
- v0.2.1 的動畫只在瀏覽器預覽驗證過（Chromium）；本機沒有 Rust，Rust 部分靠 CI 編譯
- 2026-12-03 失敗情境測試（`tests/ui/lifecycle.html`，模擬 Tauri，Chromium 連跑 3 次皆 11/11）：

  | # | 情境 | 結果 |
  | --- | --- | --- |
  | F1 | 啟動時沒事：畫面上什麼都沒有、請 Rust 隱藏 | ✅ |
  | F2 | 卡片從角落出來、回報的面板大小正確 | ✅ |
  | F3 | 沒事時先收回、只隱藏一次、不留空條 | ✅ |
  | F4 | 收回途中來了新卡片：卡片留著、不隱藏 | ✅ |
  | F5 | 收回途中又收到「沒事」（工作中的 session 一直送 hook） | ❌→✅ 原本會立刻隱藏、切斷動畫；已修 |
  | F6 | 顯示中重新整理（30 秒一次）不重播動畫 | ✅ |
  | F7 | 快速來回切換 20 次，最後狀態正確 | ✅ |
  | F8 | 動畫完全沒跑時，400ms 後備計時器仍會隱藏 | ✅ |
  | F9 | 工作列在下方：從右下角出來，切回上方後恢復 | ✅ |
  | F10 | 收回途中按不到按鈕 | ✅ |
  | F11 | 很長的清單：卡片限高、可捲動 | ❌→✅ 原本超過 640px 會被切掉、按不到（v0.2.0 以前就有）；已修 |

  Rust 端靜態檢查：`hide` 會再確認 hub 是 Hidden 才隱藏；同步 command 與 `push` 都在主執行緒，不會互相穿插。
  **剩餘風險**（只能實機測）：Rust 編譯、WebView2 透明區域是否真的被裁切；卡片顯示時，左側 20px、下方 24px 的透明陰影區仍會擋點擊；網頁當掉時面板不會自己隱藏。

- 2026-12-03 v0.3.0 打字作答測試：
  - core：`core/tests/hub.rs` 新增 5 個測試（打字答案放進 `updatedInput.answers` 且去掉前後空白；打「deny」仍是答案；空白 / 超過 2000 字被拒、問題保持開著；權限請求不收文字；app 已答完回 `TooLate`）。**本機沒有 Rust，尚未執行，要等 CI**
  - UI：`tests/ui/lifecycle.html` 新增 T1–T11，連同 F1–F11 在 Chromium 連跑 3 次皆 22/22（Other 才拿鍵盤、Enter 送出 trim 後的字、Esc 還鍵盤、重新整理保留文字 / 焦點 / 游標、卡片收起或在 app 答完時還鍵盤、輸入法選字的 Enter 不送出、空白不送、Rust 拒絕時保留文字、點別處還鍵盤但保留草稿、Windows 不給鍵盤時提示）
  - 測試環境注意：預覽面板隱藏時 `document.hasFocus()` 為 false，`.blur()` 不觸發事件，所以 T10 直接派送 blur 事件

## 待確認

- v0.4.0：WebView2 透明視窗裡的 `backdrop-filter` blur 是否正常；滑過時面板變高、移開時縮回，會不會因視窗大小改變而閃爍或誤觸發 mouseleave
- **v0.3.0：Claude Code 是否接受「不在選項裡」的答案**（hook 的 `updatedInput.answers`）。目前是從格式推論（app 的 Other 也是這樣送），要在 Windows 上實測
- v0.3.0：按 Other 後面板真的拿到鍵盤（`SetForegroundWindow` 的前景鎖規則）、WebView2 裡的輸入框能打字（含中文輸入法）、送出 / Esc / 點別處後焦點回到原本的視窗
- Always allow：Claude app（桌面版）的 PermissionRequest hook 是否真的帶 `permission_suggestions`（文件只有一個範例，沒說一定會有）；桌面 session 是否會套用 `updatedPermissions`、寫進 `.claude/settings.local.json`；Rust 編譯（本機沒有 Rust，只能靠 CI）
- v0.2.1：Windows 實機上卡片收回後視窗真的消失、不再擋住滑鼠點擊；動畫在 WebView2 是否順暢
- v0.2.0 在 Windows 編譯與自動 Release
- `claude://` 能否叫出 MSIX 版 Claude app
- 新版 Claude app 的 Code session 清單位置

## 下一步

- README 示範 GIF（可用 `ui/index.html` 預覽頁錄）
- 一次問好幾題、可複選的問題卡片（目前仍只能在 app 裡答）
- 回覆功能、Codex / Cursor 支援、鍵盤操作
