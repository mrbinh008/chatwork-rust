# THK Sample DevKit — Starter Plugin Template

Khung plugin mẫu đầy đủ cho **THK-Chat Native (Rust + Iced 0.14)** minh họa toàn bộ khả năng mở rộng trong 1 gói duy nhất:

- **Custom Theme (`theme`)**: Bảng màu **DevKit Emerald** kế thừa từ `tokyo-night`.
- **Composer Actions & Slash Commands (`composer_actions`)**:
  - `/daily` — Chèn mẫu **Daily Report** điền sẵn `{{date}}` và `{{room_name}}`.
  - `/meeting` — Chèn mẫu **Biên bản họp** kèm ngày giờ, phòng chat và người ghi chú.
  - `/sample-script` — Gọi script ngoài (`scripts/transform.ps1` trên Windows hoặc `scripts/transform.sh` trên macOS/Linux) qua giao thức JSON `stdin`/`stdout`.
- **Message Actions (`message_actions`)**:
  - **Đóng gói Ticket `[info]`** — Đưa nội dung + link tin nhắn vào khung soạn tin.
  - **Copy dạng Markdown** — Sao chép tin nhắn sang blockquote Markdown.
  - **Tra cứu Google** — Mở trình duyệt tìm kiếm với `{{message_body_encoded}}`.

> **English Summary:** A complete starter plugin for THK-Chat demonstrating custom themes, composer slash commands, message hover actions, and an external script hook (`scripts/transform.ps1`).

---

## 1. Cách cài đặt / Installation

### Cách A — Cài trực tiếp trong ứng dụng (Khuyên dùng)
1. Mở **THK-Chat** → **Cài đặt (Settings)** → tab **Plugin**.
2. Nhấn **+ Cài Plugin** (hoặc chọn file `plugin.json` / thư mục `plugins/sample-plugin-template`).
   - *Lưu ý:* Nếu muốn cài đầy đủ cả thư mục `scripts/transform.ps1`, hãy sao chép nguyên thư mục theo **Cách B** hoặc dùng nút tạo mẫu sẵn trong tab **Plugin**.
3. Để chạy action `run_command` (`/sample-script`), bật tùy chọn **"Cho phép chạy Script ngoài"** trong **Cài đặt → Plugin**.

### Cách B — Sao chép thủ công vào thư mục Plugin
Sao chép toàn bộ thư mục `sample-plugin-template` vào thư mục plugin của ứng dụng:

- **Windows:**
  ```powershell
  Copy-Item -Recurse "plugins\sample-plugin-template" "$env:APPDATA\Chatwork\plugins\thk-sample-devkit"
  ```
- **macOS (`THK-Chat.app` — Rust Native Universal `THK_MAC_BACKEND=rust`):**
  ```bash
  mkdir -p "$HOME/Library/Application Support/Chatwork/plugins"
  cp -R plugins/sample-plugin-template "$HOME/Library/Application Support/Chatwork/plugins/thk-sample-devkit"
  chmod +x "$HOME/Library/Application Support/Chatwork/plugins/thk-sample-devkit/scripts/transform.sh"
  ```
  - Để dùng script hook trên macOS, đổi action `format-upper-script` trong `plugin.json` sang `"program": "/bin/sh", "args": ["scripts/transform.sh"]` (hoặc dùng nút tạo mẫu sẵn trong **Cài đặt → Plugin**, app sẽ tự cấu hình đúng `powershell.exe` trên Windows và `/bin/sh` trên macOS!).
  - Thư mục theme độc lập trên macOS: `~/Library/Application Support/Chatwork/themes/`.
- Sau đó mở **Cài đặt → Plugin → Quét lại thư mục** (Reload) để tải ngay không cần khởi động lại app.

---

## 2. Cấu trúc thư mục / Directory Layout

```text
thk-sample-devkit/
├── plugin.json            # Manifest v1: metadata, permissions, theme, actions
├── scripts/
│   ├── transform.ps1      # Script hook ngoài cho Windows (PowerShell 5.1+/7+)
│   └── transform.sh       # Script hook ngoài cho macOS/Linux (POSIX /bin/sh + python3/awk fallback)
└── README.md              # Tài liệu hướng dẫn nhanh này
```

---

## 3. Tùy biến nhanh / Quick Customization

### Đổi màu giao diện (`theme`)
Chỉnh trường `theme.base` (chọn bất kỳ theme gốc nào như `"dark"`, `"light"`, `"tokyo-night"`, `"catppuccin-mocha"`, `"dracula"`, `"nord"`, `"gruvbox-dark"`, `"github-light"`, `"catppuccin-latte"`, `"solarized-light"`) và ghi đè bất kỳ token màu nào trong `theme.colors` bằng mã `#RRGGBB` hoặc `#RRGGBBAA`. Khi plugin được bật, theme sẽ tự động xuất hiện trong **Cài đặt → Giao diện**.

### Thêm Slash Command hoặc Message Action
Thêm phần tử mới vào `composer_actions` hoặc `message_actions` trong `plugin.json` với 1 trong 4 loại action:
- `insert_template` — Chèn BBCode/văn bản vào ô soạn tin.
- `copy_template` — Sao chép vào clipboard.
- `open_url` — Mở đường dẫn `http://` hoặc `https://` bằng trình duyệt mặc định.
- `run_command` — Thực thi script ngoài (hỗ trợ `powershell.exe`, `pwsh`, `sh`, `/bin/sh`, `bash`, `/bin/bash`, `python`, `python3`, `node`, `deno`, `bun` hoặc file thực thi đặt bên trong thư mục plugin).

#### Ví dụ dùng POSIX Shell (macOS/Linux) / Python / Node.js / Binary Rust thay cho PowerShell
```json
{
  "type": "run_command",
  "program": "/bin/sh",
  "args": ["scripts/transform.sh"]
}
```
```json
{
  "type": "run_command",
  "program": "python3",
  "args": ["scripts/my_hook.py"]
}
```
```json
{
  "type": "run_command",
  "program": "node",
  "args": ["scripts/my_hook.mjs"]
}
```
```json
{
  "type": "run_command",
  "program": "bin/my-rust-helper.exe",
  "args": ["--mode", "summary"]
}
```

---

## 4. Viết Native Rust Feature Module (Hiệu năng tối đa)

Nếu bạn muốn phát triển tính năng tích hợp sâu vào binary **THK-Chat** (0ms độ trễ, không cần runtime ngoài):

1. Sao chép file mẫu `src/plugins/sample_module.rs` sang `src/plugins/<ten_module>.rs`.
2. Cài đặt trait `crate::plugins::AppModule` (`id()`, `metadata()`, `execute(...)`).
3. Khai báo `pub mod <ten_module>;` và đăng ký 1 dòng trong `ModuleRegistry::with_builtin_modules()` tại `src/plugins/mod.rs`.

Xem tài liệu đầy đủ về toàn bộ schema, danh sách biến mẫu, 58 token màu giao diện và hướng dẫn phát triển Native Module tại **[`docs/PLUGIN_SDK.md`](../../docs/PLUGIN_SDK.md)**.
