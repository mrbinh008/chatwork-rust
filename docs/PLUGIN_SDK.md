# THK-Chat Plugin & Module SDK Reference (v1)

Tài liệu kỹ thuật chính thức dành cho lập trình viên xây dựng **Plugin ngoài (External Plugins)**, **Theme tùy chỉnh (Custom Theme Plugins)** và **Module Rust tích hợp sâu (Native Rust Feature Modules)** cho **THK-Chat Native (Rust + Iced 0.14)**.

---

## 1. Kiến trúc mở rộng tổng quan (Extensibility Architecture)

THK-Chat hỗ trợ **3 lớp mở rộng** độc lập để cân bằng giữa sự tiện lợi (không cần biên dịch) và hiệu năng Native thuần Rust:

| Lớp mở rộng | Vị trí lưu trữ | Không cần biên dịch? | Khả năng |
|---|---|---|---|
| **1. External Plugins** | Windows: `%APPDATA%\Chatwork\plugins\<slug>\plugin.json`<br>macOS: `~/Library/Application Support/Chatwork/plugins/<slug>/plugin.json`<br>*(hoặc single-file `plugins/<slug>.plugin.json`)* | Có (tải động + reload nóng) | Theme override, Slash Commands (`/daily`, ...), Composer Actions, Message Actions, External Script Hooks (PowerShell / `/bin/sh` / `bash` / Python / Node / Binary) |
| **2. Standalone Theme Plugins** | Windows: `%APPDATA%\Chatwork\themes\<slug>.json`<br>macOS: `~/Library/Application Support/Chatwork/themes/<slug>.json` | Có (Import/Export trực tiếp trong Settings) | Ghi đè toàn bộ 58 token màu giao diện trên nền 10 built-in theme |
| **3. Native Rust Modules** | `src/plugins/<module>.rs` (implement `AppModule`) | Biên dịch vào binary `THK-Chat` (Windows & macOS Universal) | Thực thi in-process 0ms, truy cập trực tiếp `domain::bbcode`, `folders`, `mention`, `formatting` không cần tiến trình phụ |

> **Đường dẫn thư mục dữ liệu ứng dụng (`data_dir`):**
> - **Windows:** `%APPDATA%\Chatwork\` (`C:\Users\<User>\AppData\Roaming\Chatwork\`)
>   - Plugins: `%APPDATA%\Chatwork\plugins\`
>   - Themes: `%APPDATA%\Chatwork\themes\`
> - **macOS (Rust Native Universal — `THK_MAC_BACKEND=rust`):** `~/Library/Application Support/Chatwork/`
>   - Plugins: `~/Library/Application Support/Chatwork/plugins/`
>   - Themes: `~/Library/Application Support/Chatwork/themes/`
> - **Biến môi trường cách ly (test/dev):** `THK_CHAT_CONFIG_DIR=<absolute_path>`

```text
<data_dir>/                         # %APPDATA%\Chatwork (Win) | ~/Library/Application Support/Chatwork (macOS)
├── config.json                     # Cấu hình ứng dụng (KHÔNG lưu token/API key)
├── session.dat                     # Phiên Chatwork mã hóa DPAPI (Win) / 0600 vault (macOS)
├── ai_keys.dat                     # AI API keys mã hóa DPAPI (Win) / 0600 vault (macOS)
├── cache.redb                      # Cache cục bộ (rooms, messages, drafts, folders)
├── themes/
│   └── my-theme.json               # Standalone Theme Plugin v1
└── plugins/
    ├── simple-snippets.plugin.json # External Plugin dạng 1 file đơn
    └── thk-sample-devkit/          # External Plugin dạng thư mục đầy đủ
        ├── plugin.json             # Manifest v1 (bắt buộc)
        └── scripts/
            ├── transform.ps1       # Script hook cho Windows (PowerShell)
            └── transform.sh        # Script hook cho macOS/Linux (POSIX /bin/sh)
```

---

## 2. Schema `plugin.json` (Schema v1)

Tệp `plugin.json` tuân theo định dạng UTF-8 JSON (tối đa **512 KiB**; khi import cả thư mục giới hạn **4 MiB** và tối đa **64 tệp** thông thường, bỏ qua symlink/tệp ẩn).

### 2.1 Cấu trúc đầy đủ (`PluginManifest`)

```json
{
  "schema_version": 1,
  "id": "thk-sample-devkit",
  "name": "THK Sample DevKit",
  "version": "1.0.0",
  "author": "THK Developer",
  "description": "Mô tả ngắn gọn về plugin.",
  "min_app_version": "2.26.22",
  "enabled_by_default": true,
  "permissions": [
    "theme.override",
    "composer.insert",
    "clipboard.write",
    "open.url",
    "exec.command"
  ],
  "theme": {
    "id": "devkit-emerald",
    "name": "DevKit Emerald (Plugin)",
    "description": "Mô tả theme tùy chọn",
    "base": "tokyo-night",
    "colors": {
      "header_bg": "#0B1220",
      "accent_primary": "#10B981"
    }
  },
  "composer_actions": [
    {
      "id": "daily-report",
      "label": "Daily Report",
      "slash_command": "/daily",
      "description": "Chèn mẫu báo cáo cuối ngày",
      "action": {
        "type": "insert_template",
        "template": "[info][title]Daily Report - {{date}}[/title]...[/info]"
      }
    }
  ],
  "message_actions": [
    {
      "id": "pack-ticket",
      "label": "Đóng gói Ticket [info]",
      "description": "Chuyển tin nhắn thành khối [info]",
      "action": {
        "type": "insert_template",
        "template": "[info][title]Ticket từ {{sender_name}}[/title]{{message_body}}[/info]"
      }
    }
  ]
}
```

### 2.2 Chi tiết các trường Manifest

| Trường | Kiểu | Bắt buộc | Mặc định | Quy tắc kiểm tra |
|---|---|---|---|---|
| `schema_version` | `u32` | Không | `1` | Phải `<= 1` (hiện hỗ trợ v1). |
| `id` | `string` | Không | Lấy từ tên thư mục / `name` | Tự chuẩn hóa thành slug ASCII `[a-z0-9_-]`, không chứa `/` hay `..`. |
| `name` | `string` | **Có** | — | Không rỗng; hiển thị trong **Cài đặt → Plugin** và menu action. |
| `version` | `string` | Không | `""` | Chuỗi phiên bản (ví dụ `"1.0.0"`). |
| `author` | `string` | Không | `""` | Tên tác giả hoặc team phát triển. |
| `description` | `string` | Không | `""` | Mô tả hiển thị dưới thẻ plugin. |
| `min_app_version` | `string` | Không | `""` | Phiên bản THK-Chat tối thiểu khuyến nghị (ví dụ `"2.26.22"`). |
| `enabled_by_default` | `bool` | Không | `true` | Trạng thái bật mặc định khi mới cài đặt. |
| `permissions` | `string[]` | Không | `[]` | Danh sách quyền khai báo (xem Mục 2.3). |
| `theme` | `object \| null` | Không | `null` | Đóng góp theme (`PluginThemeContribution`). Tự xuất hiện ở **Cài đặt → Giao diện** khi plugin đang bật. |
| `composer_actions` | `array` | Không | `[]` | Tối đa **32** action cho thanh công cụ soạn tin & Slash Command. |
| `message_actions` | `array` | Không | `[]` | Tối đa **32** action hiển thị trên menu thao tác tin nhắn. |

#### Quy tắc `composer_actions` & `message_actions`
- `id` (`string`, bắt buộc): Định danh duy nhất trong plugin, không rỗng.
- `label` (`string`, bắt buộc): Nhãn hiển thị trên nút / menu, không rỗng.
- `slash_command` (`string`, chỉ ở `composer_actions`, tùy chọn): Tự động chuẩn hóa có dấu `/` đứng đầu, chữ thường ASCII `[a-z0-9_-]` (ví dụ `"/daily"`, `"/meeting"`, `"/sample-script"`). Khớp khi ô soạn tin đúng bằng `/cmd` hoặc bắt đầu bằng `/cmd ` kèm tham số.
- `description` (`string`, tùy chọn): Mô tả tooltip / gợi ý.
- `action` (`PluginActionSpec`, bắt buộc): Một trong 4 loại hành động ở Mục 3.

### 2.3 Bảng quyền (Permissions)

| Quyền (`permissions`) | Enum Rust | Phạm vi cho phép |
|---|---|---|
| `"theme.override"` | `PluginPermission::ThemeOverride` | Đăng ký bảng màu tùy chỉnh trong `theme` vào bộ chọn Giao diện. |
| `"composer.insert"` | `PluginPermission::ComposerInsert` | Chèn hoặc thay thế nội dung ô soạn tin nhắn (`insert_template`, `insert_text`). |
| `"clipboard.write"` | `PluginPermission::ClipboardWrite` | Ghi văn bản vào clipboard hệ thống (`copy_template`, `copy_text`). |
| `"open.url"` | `PluginPermission::OpenUrl` | Mở liên kết `http://` hoặc `https://` qua trình duyệt mặc định (`open_url`). |
| `"exec.command"` | `PluginPermission::ExecCommand` | Chạy script hoặc tệp thực thi ngoài (`run_command`). Yêu cầu người dùng bật thêm tùy chọn **"Cho phép chạy Script ngoài"** trong **Cài đặt → Plugin**. |

---

## 3. Bốn loại Action & Giao thức Script Hook (`stdin`/`stdout`)

Trường `action` sử dụng tagged JSON theo `"type"`:

### 3.1 `insert_template`
Render mẫu văn bản với biến ngữ cảnh và chèn vào khung soạn tin hiện tại.
```json
{
  "type": "insert_template",
  "template": "[info][title]Daily Report - {{date}} ({{room_name}})[/title]• Đã hoàn thành:\n[/info]"
}
```

### 3.2 `copy_template`
Render mẫu văn bản và sao chép thẳng vào clipboard.
```json
{
  "type": "copy_template",
  "template": "> **{{sender_name}}** ({{room_name}}):\n> {{message_body}}\n>\n> Source: {{message_url}}"
}
```

### 3.3 `open_url`
Render URL và mở bằng trình duyệt mặc định. THK-Chat **chỉ cho phép** giao thức `http://` hoặc `https://`, tự động chặn ký tự điều khiển / xuống dòng / khoảng trắng chưa mã hóa. Luôn dùng biến `*_encoded` cho query string.
```json
{
  "type": "open_url",
  "url": "https://www.google.com/search?q={{message_body_encoded}}"
}
```

### 3.4 `run_command` (External Script Hook)
Chạy script PowerShell (Windows), POSIX Shell `/bin/sh` / `bash` (macOS/Linux), Python, Node.js, Deno, Bun hoặc binary biên dịch riêng đặt trong thư mục plugin.

**Ví dụ trên Windows:**
```json
{
  "type": "run_command",
  "program": "powershell.exe",
  "args": ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "scripts/transform.ps1"]
}
```

**Ví dụ trên macOS / Linux:**
```json
{
  "type": "run_command",
  "program": "/bin/sh",
  "args": ["scripts/transform.sh"]
}
```

#### Lớp bảo vệ an ninh của `run_command`
1. **Opt-in toàn cục:** Chỉ chạy khi người dùng chủ động bật **"Cho phép chạy Script ngoài"** (`allow_script_execution = true`) trong **Cài đặt → Plugin**.
2. **Khai báo quyền:** Plugin bắt buộc phải có `"exec.command"` trong `permissions`.
3. **Allowlist trình chạy:** `program` chỉ được phép là một trong các runtime tin cậy sau **HOẶC** đường dẫn tương đối tới tệp thực thi nằm **bên trong thư mục gốc của plugin** (cấm tuyệt đối `..` path traversal):
   - **Windows:** `powershell.exe`, `pwsh`
   - **macOS / Unix:** `sh`, `/bin/sh`, `bash`, `/bin/bash`
   - **Đa nền tảng:** `python`, `python3`, `node`, `deno`, `bun`
4. **Cách ly tiến trình & tài nguyên:**
   - `current_dir` = thư mục gốc của plugin (`plugin.root_dir`).
   - Windows dùng cờ `CREATE_NO_WINDOW` (`0x0800_0000`) — không nhấp nháy cửa sổ console.
   - Timeout cứng **15 giây** (tự động diệt cả cây tiến trình bằng `taskkill /F /T /PID` trên Windows và `SIGKILL` trên macOS/Unix khi quá hạn).
   - Giới hạn dữ liệu `stdout` tối đa **64 KiB**.
   - `open_url` trả về từ script vẫn đi qua bộ kiểm duyệt `validate_open_url` (`http://`/`https://`).
5. **Không bao giờ rò rỉ bí mật:** `stdin` chỉ truyền ngữ cảnh công khai của phòng/tin nhắn, **tuyệt đối không** chứa Chatwork cookie, `_t` access token hay AI API key.

#### Giao thức JSON `STDIN` (`PluginHookInput`)
THK-Chat ghi 1 đối tượng JSON UTF-8 duy nhất vào `stdin` rồi đóng luồng `stdin`:
```json
{
  "action_id": "format-upper-script",
  "date": "2026-12-18",
  "time": "09:45",
  "datetime": "2026-12-18 09:45",
  "room_id": 123456789,
  "room_name": "THK Engineering",
  "user_name": "Nguyen Van A",
  "draft": "/sample-script fix login timeout",
  "message_id": "",
  "sender_name": "",
  "message_body": "",
  "message_url": ""
}
```

#### Giao thức JSON `STDOUT` (`PluginHookOutput`)
Script ghi 1 đối tượng JSON UTF-8 duy nhất ra `stdout` (nếu `stdout` không phải JSON hợp lệ, THK-Chat sẽ coi toàn bộ văn bản đã trim là `insert_text` một cách an toàn):
```json
{
  "insert_text": "[info][title]Transformed[/title]• FIX LOGIN TIMEOUT[/info]",
  "replace_draft": true,
  "copy_text": null,
  "open_url": null,
  "toast": "THK Sample Script đã chạy thành công!"
}
```

| Trường `stdout` | Kiểu | Ý nghĩa |
|---|---|---|
| `insert_text` | `string \| null` | Văn bản chèn vào khung soạn tin. |
| `replace_draft` | `bool` (mặc định `false`) | `true` = thay thế toàn bộ nội dung hiện có trong khung soạn tin; `false` = chèn nối tiếp. |
| `copy_text` | `string \| null` | Văn bản sao chép vào clipboard. |
| `open_url` | `string \| null` | Đường dẫn `http://`/`https://` mở trong trình duyệt mặc định. |
| `toast` | `string \| null` | Thông báo ngắn hiển thị góc màn hình sau khi chạy xong. |

#### Ví dụ tối giản bằng Python (`scripts/hook.py`)
```python
import json, sys

ctx = json.load(sys.stdin)
draft = (ctx.get("draft") or "").strip()
out = {
    "insert_text": f"[code]\n{draft}\n[/code]",
    "replace_draft": True,
    "toast": f"Đã bọc code cho phòng {ctx.get('room_name', '')}"
}
sys.stdout.write(json.dumps(out, ensure_ascii=False))
```

#### Ví dụ tối giản bằng Node.js (`scripts/hook.mjs`)
```javascript
import fs from "node:fs";

const ctx = JSON.parse(fs.readFileSync(0, "utf8") || "{}");
const out = {
  copy_text: `[${ctx.date}] ${ctx.sender_name}: ${ctx.message_body}`,
  toast: "Đã copy qua Node.js hook!"
};
process.stdout.write(JSON.stringify(out));
```

> **Lưu ý trên Windows PowerShell 5.1 (`powershell.exe`):** Luôn đặt `[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false)` và `[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)` đầu file (như mẫu `plugins/sample-plugin-template/scripts/transform.ps1`) để tiếng Việt & tiếng Nhật không bị lỗi font OEM code page.

---

## 4. Danh sách Biến Mẫu (Template Variables)

Áp dụng cho `insert_template`, `copy_template` và `open_url`:

| Biến mẫu | Ngữ cảnh có sẵn | Mô tả |
|---|---|---|
| `{{date}}` | Mọi action | Ngày địa phương hiện tại (`YYYY-MM-DD`). |
| `{{time}}` | Mọi action | Giờ địa phương hiện tại (`HH:MM`). |
| `{{datetime}}` | Mọi action | Ngày giờ đầy đủ (`YYYY-MM-DD HH:MM`). |
| `{{room_id}}` | Mọi action | ID số của phòng chat đang mở (ví dụ `123456789`). |
| `{{room_name}}` | Mọi action | Tên phòng chat đang mở. |
| `{{user_name}}` | Mọi action | Tên hiển thị của tài khoản đang đăng nhập. |
| `{{draft}}` | Composer action | Nội dung văn bản hiện tại trong khung soạn tin. |
| `{{message_id}}` | Message action | ID của tin nhắn đang thao tác. |
| `{{sender_name}}` | Message action | Tên người gửi tin nhắn. |
| `{{message_body}}` | Message action | Nội dung tin nhắn (đã giải mã BBCode cơ bản / text). |
| `{{message_url}}` | Message action | Đường dẫn trực tiếp tới tin nhắn (`https://www.chatwork.com/#!rid...`). |

### Biến mã hóa URL (`RFC 3986 Percent-Encoded`)
Dùng an toàn trong `open_url` (giữ nguyên `A-Za-z0-9-_.~`, mã hóa UTF-8 phần còn lại):
- `{{room_name_encoded}}`
- `{{draft_encoded}}`
- `{{message_body_encoded}}`
- `{{sender_name_encoded}}`
- `{{message_url_encoded}}`

---

## 5. Custom Themes & Bảng tham chiếu đầy đủ 58 Color Tokens

### 5.1 Standalone Theme Plugin (`themes/<slug>.json`)
Ngoài việc nhúng `theme` trong `plugin.json`, bạn có thể tạo file theme độc lập đặt trong `%APPDATA%\Chatwork\themes\` (Windows) hoặc `~/Library/Application Support/Chatwork/themes/` (macOS), hoặc nhấn **Cài đặt → Giao diện → Export mẫu (.json)** rồi chỉnh sửa:

```json
{
  "schema_version": 1,
  "id": "cyber-neon",
  "name": "Cyberpunk Neon",
  "author": "Your Name",
  "version": "1.0.0",
  "description": "Theme tối tông neon hồng - xanh dương",
  "base": "tokyo-night",
  "colors": {
    "header_bg": "#0B0E1A",
    "timeline_bg": "#0E1220",
    "accent_primary": "#FF2E97"
  }
}
```

- **Định dạng màu hợp lệ:** `#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA` (có hoặc không có tiền tố `#`).
- **Giá trị `base` hỗ trợ (10 built-in themes + alias):**
  - Tối (Dark): `"dark"` (= `"chatwork-dark"`), `"tokyo-night"`, `"catppuccin-mocha"`, `"dracula"`, `"nord"`, `"gruvbox-dark"`.
  - Sáng (Light): `"light"` (= `"chatwork-light"`), `"github-light"`, `"catppuccin-latte"`, `"solarized-light"`.
- Bạn chỉ cần khai báo các token muốn ghi đè trong `colors`; mọi token còn lại tự động kế thừa từ `base`.

### 5.2 Danh sách toàn bộ 58 Color Tokens (`ChatworkPalette`)

#### A. Thanh tiêu đề toàn cục — Global Header (6 tokens)
| Token | Mặc định Light | Mặc định Dark | Vị trí áp dụng |
|---|---|---|---|
| `header_bg` | `#13202F` | `#12161B` | Nền thanh header trên cùng (48px) |
| `header_item_hover` | `#1E3248` | `#1E252D` | Nền nút trên header khi hover |
| `header_item_active` | `#284360` | `#28323E` | Nền nút trên header khi đang mở/active |
| `header_input_bg` | `#1F3247` | `#1B2129` | Nền ô tìm kiếm toàn cục (`Ctrl+K`) |
| `header_text` | `#FFFFFF` | `#E6EDF3` | Chữ và biểu tượng chính trên header |
| `header_text_muted` | `#A6B8CC` | `#8B949E` | Chữ phụ / placeholder / câu quote trên header |

#### B. Thanh phòng bên trái — Left Sidebar (4 tokens)
| Token | Mặc định Light | Mặc định Dark | Vị trí áp dụng |
|---|---|---|---|
| `sidebar_bg` | `#F5F5F4` | `#1B1F24` | Nền toàn bộ cột danh sách phòng |
| `sidebar_item_hover` | `#E8ECEF` | `#262C34` | Nền dòng phòng / thư mục khi hover |
| `sidebar_item_active` | `#DCE8F6` | `#1F354D` | Nền phòng chat đang được chọn |
| `sidebar_folder_bg` | `#ECEEEA` | `#21262D` | Nền thanh tiêu đề thư mục đa cấp |

#### C. Khung tin nhắn trung tâm — Center Timeline (4 tokens)
| Token | Mặc định Light | Mặc định Dark | Vị trí áp dụng |
|---|---|---|---|
| `timeline_bg` | `#FFFFFF` | `#161A1E` | Nền khung danh sách tin nhắn trung tâm |
| `timeline_msg_hover` | `#F7F9FB` | `#1E242B` | Nền dòng tin nhắn khi rê chuột vào |
| `timeline_mention_bg` | `#EDF7ED` | `#1B2E22` | Nền tin nhắn nhắc tên (`[To:me]` / `[toall]`) |
| `timeline_highlight_bg` | `#FFF6CC` | `#3B3216` | Nền highlight khi nhảy tới tin nhắn mục tiêu |

#### D. Cột thông tin phòng & Bề mặt nổi — Room Info & Surfaces (4 tokens)
| Token | Mặc định Light | Mặc định Dark | Vị trí áp dụng |
|---|---|---|---|
| `room_info_bg` | `#EBEFF4` | `#0D1723` | Nền cột thông tin phòng bên phải |
| `surface_elevated` | `#FFFFFF` | `#21262D` | Nền modal, popover, dropdown, thẻ nổi |
| `surface_subtle` | `#F1F3F5` | `#22272E` | Nền thẻ phụ, ô input, khung chọn |
| `surface_hover` | `#E6E9ED` | `#2C333D` | Nền thẻ phụ / nút phụ khi hover |

#### E. Đường viền — Borders (2 tokens)
| Token | Mặc định Light | Mặc định Dark | Vị trí áp dụng |
|---|---|---|---|
| `border_subtle` | `#DCDFE4` | `#2D333B` | Viền mảnh ngăn cột, thẻ, composer |
| `border_strong` | `#C2C8D0` | `#404954` | Viền đậm cho nút viền, input focus, phân cách |

#### F. Màu chữ — Text (4 tokens)
| Token | Mặc định Light | Mặc định Dark | Vị trí áp dụng |
|---|---|---|---|
| `text_primary` | `#1A1A1A` | `#E6EDF3` | Nội dung tin nhắn, tiêu đề, tên phòng |
| `text_secondary` | `#666666` | `#8B949E` | Thời gian, mô tả phụ, nhãn phụ |
| `text_muted` | `#8C959F` | `#6E7681` | Chữ mờ, gợi ý, bộ đếm, biểu tượng chưa active |
| `text_on_accent` | `#FFFFFF` | `#FFFFFF` | Màu chữ trên nền `accent_primary` (nút chính/pill active) |

#### G. Điểm nhấn & Huy hiệu — Accents & Badges (5 tokens)
| Token | Mặc định Light | Mặc định Dark | Vị trí áp dụng |
|---|---|---|---|
| `accent_primary` | `#006A9C` | `#3B9AD9` | Màu thương hiệu chính: nút Gửi, link, tab đang chọn |
| `accent_hover` | `#005580` | `#52ADE6` | Màu `accent_primary` khi hover |
| `accent_soft` | `#E6F2F8` | `#193146` | Nền nhấn nhẹ cho chip/badge/item đang chọn |
| `badge_unread` | `#2174D0` | `#2F81F7` | Huy hiệu số tin chưa đọc |
| `badge_mention` | `#E03E3E` | `#F85149` | Huy hiệu `TO` / nhắc tên |

#### H. Thẻ BBCode & Ngữ nghĩa Chatwork — BBCode Cards (11 tokens)
| Token | Mặc định Light | Mặc định Dark | Vị trí áp dụng |
|---|---|---|---|
| `tag_to_bg` | `#DFF3E5` | `#1B3B28` | Nền thẻ `[To:...]` và `[toall]` |
| `tag_to_fg` | `#196B35` | `#56D364` | Chữ thẻ `[To:...]` và `[toall]` |
| `tag_reply_bg` | `#E5F0FA` | `#1A3147` | Nền thẻ trả lời `[rp]` |
| `tag_reply_fg` | `#006A9C` | `#58A6FF` | Chữ thẻ trả lời `[rp]` |
| `info_box_border` | `#B9C7D9` | `#3B4A5E` | Viền khối `[info]` |
| `info_box_bg` | `#FAFBFD` | `#1A2029` | Nền nội dung khối `[info]` |
| `info_title_bg` | `#E8EEF7` | `#222E3D` | Nền thanh tiêu đề `[title]` trong `[info]` |
| `code_bg` | `#F4F6F8` | `#0D1117` | Nền khối mã nguồn `[code]` |
| `code_border` | `#D8DEE4` | `#30363D` | Viền khối mã nguồn `[code]` |
| `quote_border` | `#94A9C4` | `#4C627D` | Đường kẻ trái khối trích dẫn `[qt]` |
| `quote_bg` | `#F7F9FC` | `#1C222B` | Nền khối trích dẫn `[qt]` |

#### I. Cảm xúc, Dịch thuật & Trạng thái khung chat (9 tokens)
| Token | Mặc định Light | Mặc định Dark | Vị trí áp dụng |
|---|---|---|---|
| `reaction_bg` | `#F0F2F5` | `#252B33` | Nền pill reaction chưa bấm |
| `reaction_active_bg` | `#DCEEFF` | `#1C3752` | Nền pill reaction bạn đã bấm |
| `reaction_active_border` | `#2174D0` | `#3B9AD9` | Viền pill reaction bạn đã bấm |
| `translation_bg` | `#F2F7FF` | `#172230` | Nền khối bản dịch THK dưới tin nhắn |
| `translation_border` | `#BDD6F7` | `#2D4D70` | Viền khối bản dịch THK |
| `unread_divider` | `#E03E3E` | `#F85149` | Đường phân cách `"Tin nhắn chưa đọc"` |
| `quick_leave_bg` | `#EEF7F0` | `#172B1F` | Nền thẻ **THK Quick Leave** ở cột phải |
| `quick_leave_border` | `#A4D4B4` | `#2E5C40` | Viền thẻ **THK Quick Leave** |
| `edit_banner_bg` | `#FFF8E6` | `#2F2715` | Nền thanh trạng thái `"Đang sửa tin nhắn"` |

#### J. Trạng thái ngữ nghĩa — Semantic Status (5 tokens)
| Token | Mặc định Light | Mặc định Dark | Vị trí áp dụng |
|---|---|---|---|
| `task_overdue` | `#D93025` | `#F85149` | Nhãn / đường viền nhiệm vụ quá hạn |
| `success` | `#1A7F37` | `#3FB950` | Trạng thái thành công, hoàn thành, đã kết nối |
| `warning` | `#B76E00` | `#D29922` | Cảnh báo, chưa cấu hình, đang kết nối lại |
| `danger` | `#D93025` | `#F85149` | Lỗi, nút xóa, hành động nguy hiểm |
| `danger_soft` | `#FDECEC` | `#3B1B1D` | Nền hộp thông báo lỗi / vùng nguy hiểm |

#### K. Đổ bóng, Phủ nền & Thanh cuộn — Overlays & Scrollbars (4 tokens)
| Token | Mặc định Light | Mặc định Dark | Vị trí áp dụng |
|---|---|---|---|
| `backdrop` | `#00000073` | `#0000009E` | Lớp màn mờ phía sau các hộp thoại modal |
| `shadow_color` | `#00000024` | `#0000006B` | Bóng đổ cho popover, menu, modal card |
| `scrollbar_thumb` | `#6666664D` | `#8B949E47` | Thanh cuộn mảnh ở trạng thái nghỉ |
| `scrollbar_thumb_hover` | `#6666668C` | `#8B949E85` | Thanh cuộn mảnh khi rê chuột / kéo |

---

## 6. Hướng dẫn phát triển Native Rust Feature Module (`AppModule`)

Khi cần xây dựng một tính năng mới chạy **in-process thuần Rust** (không cần script ngoài, phản hồi tức thì, tái sử dụng trực tiếp `crate::domain::*`), hãy cài đặt trait `crate::plugins::AppModule`.

### 6.1 Định nghĩa Trait & Struct nền tảng (`src/plugins/mod.rs`)

```rust
use crate::domain::plugins::{LoadedPlugin, PluginTemplateVars};
use std::path::PathBuf;

#[derive(Debug, Clone, Default)]
pub struct PluginExecutionContext {
    pub vars: PluginTemplateVars,
    pub plugin_root_dir: Option<PathBuf>,
    pub allow_script_execution: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginActionOutcome {
    pub insert_text: Option<String>,
    pub replace_draft: bool,
    pub copy_text: Option<String>,
    pub open_url: Option<String>,
    pub toast: Option<String>,
}

pub trait AppModule: Send + Sync {
    fn id(&self) -> &'static str;
    fn metadata(&self) -> LoadedPlugin;
    fn execute(
        &self,
        action_id: &str,
        ctx: &PluginExecutionContext,
    ) -> Result<PluginActionOutcome, String>;
}
```

### 6.2 Các bước thêm một Native Module mới (3 bước)

#### Bước 1: Tạo tệp mới từ mẫu `src/plugins/sample_module.rs`
Ví dụ tạo `src/plugins/release_checklist.rs`:

```rust
use std::path::PathBuf;

use crate::domain::plugins::{
    LoadedPlugin, PluginActionSpec, PluginComposerAction, PluginPermission,
};
use crate::plugins::{AppModule, PluginActionOutcome, PluginExecutionContext};

pub struct ReleaseChecklistModule;

impl AppModule for ReleaseChecklistModule {
    fn id(&self) -> &'static str {
        "thk-release-checklist"
    }

    fn metadata(&self) -> LoadedPlugin {
        LoadedPlugin {
            id: self.id().to_string(),
            name: "THK Release Checklist".to_string(),
            version: "1.0.0".to_string(),
            author: "THK Team".to_string(),
            description: "Tạo nhanh checklist trước khi deploy production.".to_string(),
            enabled_by_default: true,
            permissions: vec![PluginPermission::ComposerInsert],
            theme: None,
            composer_actions: vec![PluginComposerAction {
                id: "insert-release-checklist".to_string(),
                label: "Release Checklist".to_string(),
                slash_command: Some("/release".to_string()),
                description: "Chèn checklist release tự động điền ngày & phòng".to_string(),
                action: PluginActionSpec::InsertTemplate {
                    template: String::new(), // Native module tự xử lý trong execute()
                },
            }],
            message_actions: Vec::new(),
            root_dir: PathBuf::new(),
            manifest_path: PathBuf::new(),
            is_builtin_module: true,
        }
    }

    fn execute(
        &self,
        action_id: &str,
        ctx: &PluginExecutionContext,
    ) -> Result<PluginActionOutcome, String> {
        match action_id {
            "insert-release-checklist" => {
                let body = format!(
                    "[info][title]Release Checklist - {} ({})[/title]\
                     [ ] Pass toàn bộ cargo test\n\
                     [ ] Kiểm tra migration & rollback plan\n\
                     [ ] Thông báo QA verify sau deploy\n\
                     Người phụ trách: {}[/info]",
                    ctx.vars.date, ctx.vars.room_name, ctx.vars.user_name
                );
                Ok(PluginActionOutcome {
                    insert_text: Some(body),
                    replace_draft: false,
                    toast: Some("Đã chèn Release Checklist!".to_string()),
                    ..PluginActionOutcome::default()
                })
            }
            other => Err(format!("Unknown action_id '{other}' for {}", self.id())),
        }
    }
}
```

#### Bước 2: Đăng ký 1 dòng trong `src/plugins/mod.rs`
```rust
pub mod release_checklist;
pub mod sample_module;

impl ModuleRegistry {
    pub fn with_builtin_modules() -> Self {
        Self {
            modules: vec![
                Box::new(sample_module::SampleQuickToolsModule),
                Box::new(release_checklist::ReleaseChecklistModule), // <- Thêm 1 dòng tại đây
            ],
        }
    }
}
```

#### Bước 3: Viết Unit Test độc lập
```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_release_checklist_with_room_and_date() {
        let module = ReleaseChecklistModule;
        let mut ctx = PluginExecutionContext::default();
        ctx.vars.date = "2026-12-18".into();
        ctx.vars.room_name = "Deploy".into();
        ctx.vars.user_name = "Alice".into();

        let out = module.execute("insert-release-checklist", &ctx).unwrap();
        let text = out.insert_text.unwrap();
        assert!(text.contains("2026-12-18"));
        assert!(text.contains("Deploy"));
        assert!(text.contains("Alice"));
    }
}
```

Sau khi biên dịch, module mới tự động xuất hiện trong **Cài đặt → Plugin** (với nhãn Built-in Module), hỗ trợ bật/tắt độc lập, kích hoạt qua nút Composer / Slash Command `/release`, và hoàn toàn không phải sửa UI cốt lõi!

### 6.3 Đóng gói & chạy trên macOS Universal (`THK_MAC_BACKEND=rust`)

Bản macOS mặc định sử dụng **Rust Native UI (`THK_MAC_BACKEND=rust`)** biên dịch Universal binary (`aarch64-apple-darwin` + `x86_64-apple-darwin`) thống nhất 1 codebase duy nhất với Windows — mọi Native Module (`src/plugins/`), Theme Plugin (`~/Library/Application Support/Chatwork/themes/`), và External Plugin (`~/Library/Application Support/Chatwork/plugins/`) hoạt động đồng nhất trên cả Apple Silicon lẫn Intel Mac:

```bash
# Chạy toàn bộ unit test và đóng gói THK-Chat.app Universal (mặc định THK_MAC_BACKEND=rust)
cargo test --locked
bash build-mac.sh --universal

# Hoặc chỉ định tường minh backend Rust:
THK_MAC_BACKEND=rust bash mac/build-universal.sh
```

> **Mẹo đa nền tảng cho script hook:** Hãy phân phối cả `scripts/transform.ps1` (Windows) và `scripts/transform.sh` (macOS/Linux, dùng line ending `LF` và `chmod +x`), hoặc viết hook bằng `python3` / `node` để chạy giống nhau 100% trên cả hai hệ điều hành.

---

## 7. Khắc phục sự cố nhanh (Troubleshooting)

- **Plugin không hiện sau khi copy vào thư mục `plugins/` (`%APPDATA%\Chatwork\plugins\` hoặc `~/Library/Application Support/Chatwork/plugins/`):** Nhấn **Cài đặt → Plugin → Quét lại thư mục** và kiểm tra khung cảnh báo lỗi màu vàng nếu `plugin.json` sai cú pháp JSON hoặc thiếu trường `name`.
- **Slash command không kích hoạt:** Kiểm tra plugin đang được bật (Enabled) và `slash_command` chỉ gồm chữ thường ASCII `[a-z0-9_-]` (ví dụ `"/daily"`).
- **Lỗi khi chạy `run_command`:** Đảm bảo:
  1. Đã bật **"Cho phép chạy Script ngoài"** trong **Cài đặt → Plugin**.
  2. `"exec.command"` đã có trong `permissions` của `plugin.json`.
  3. `program` thuộc allowlist (`powershell.exe`, `pwsh`, `sh`, `/bin/sh`, `bash`, `/bin/bash`, `python`, `python3`, `node`, `deno`, `bun`) hoặc là tệp thực thi nằm bên trong thư mục plugin (không có `..`), chạy xong dưới 15 giây.
  4. Trên macOS/Linux, script `.sh` dùng ký tự xuống dòng Unix **`LF`** (`\n`, không phải `CRLF`) và có quyền thực thi (`chmod +x scripts/transform.sh`).
- **Lỗi font tiếng Việt từ script PowerShell:** Kiểm tra đã đặt `[Console]::InputEncoding` và `[Console]::OutputEncoding` sang UTF-8 không BOM như trong `plugins/sample-plugin-template/scripts/transform.ps1`.
