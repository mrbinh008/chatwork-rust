#!/bin/sh
# THK-Chat External Script Hook Sample (POSIX sh / macOS & Linux)
# -----------------------------------------------------------------------------
# 1:1 parity with scripts/transform.ps1 for macOS & Unix hosts.
#
# Protocol:
#   - THK-Chat launches this script with working directory = plugin root folder.
#   - THK-Chat writes a single UTF-8 JSON object to STDIN containing ONLY safe
#     contextual fields (NEVER session cookies, tokens, or API keys):
#       {
#         "action_id": "...",
#         "room_id": 123456,
#         "room_name": "...",
#         "user_name": "...",
#         "draft": "...",
#         "message_id": "...",
#         "message_body": "...",
#         "sender_name": "...",
#         "message_url": "...",
#         "date": "YYYY-MM-DD",
#         "time": "HH:MM",
#         "datetime": "YYYY-MM-DD HH:MM"
#       }
#   - Script writes a single UTF-8 JSON object to STDOUT (max 64 KiB, timeout 15s):
#       {
#         "insert_text": "...",      # Optional: text to insert into composer
#         "replace_draft": false,    # Optional: true to replace entire draft
#         "copy_text": "...",        # Optional: text to copy to clipboard
#         "open_url": "https://...", # Optional: http/https URL to open
#         "toast": "..."             # Optional: notification banner text
#       }
# -----------------------------------------------------------------------------

set -eu

# Preferred path: python3 (when genuinely installed — verify with `python3 -c` so
# stub shims like macOS's uninitialized /usr/bin/python3 or Windows Store aliases
# fall through cleanly to the pure POSIX sh + awk implementation below).
if command -v python3 >/dev/null 2>&1 && python3 -c "import sys" >/dev/null 2>&1; then
    exec python3 -c '
import datetime, json, re, sys

def get_field(obj, name, fallback=""):
    if isinstance(obj, dict):
        val = obj.get(name)
        if val is not None:
            return str(val)
    return fallback

try:
    raw = sys.stdin.read()
    ctx = json.loads(raw) if raw.strip() else {}
    now = datetime.datetime.now()
    room_name = get_field(ctx, "room_name", "Chatwork") or "Chatwork"
    user_name = get_field(ctx, "user_name", "Developer") or "Developer"
    date_str = get_field(ctx, "date", now.strftime("%Y-%m-%d")) or now.strftime("%Y-%m-%d")
    time_str = get_field(ctx, "time", now.strftime("%H:%M")) or now.strftime("%H:%M")
    draft = get_field(ctx, "draft", "").strip()
    msg_body = get_field(ctx, "message_body", "").strip()

    # Strip leading "/sample-script" trigger if invoked as a slash command.
    m = re.match(r"^/sample-script(?:\s+(.*))?$", draft, flags=re.DOTALL)
    if m:
        draft = (m.group(1) or "").strip()

    source_text = draft if draft else msg_body
    replace_draft = False

    if source_text:
        lines = [ln.strip() for ln in source_text.splitlines() if ln.strip()]
        bullets = "\n".join("• " + ln.upper() for ln in lines)
        insert_text = (
            f"[info][title]Transformed Summary - {date_str} {time_str} ({room_name})[/title]"
            f"{bullets}\n[hr]By: {user_name}[/info]"
        )
        replace_draft = bool(draft)
    else:
        insert_text = (
            f"[info][title]THK Sample Script - {date_str} {time_str} ({room_name})[/title]"
            f"Người thực hiện: {user_name}\n"
            f"Mẹo: Gõ nội dung trong ô chat hoặc dùng \x27/sample-script nội dung của bạn\x27 "
            f"để tự động định dạng thành khối [info].[/info]"
        )

    out = {
        "insert_text": insert_text,
        "replace_draft": replace_draft,
        "toast": "THK Sample Script đã chạy thành công!",
    }
    sys.stdout.write(json.dumps(out, ensure_ascii=False, separators=(",", ":")))
except Exception as exc:
    err_out = {"toast": f"THK Sample Script lỗi: {exc}"}
    sys.stdout.write(json.dumps(err_out, ensure_ascii=False, separators=(",", ":")))
    sys.exit(1)
'
fi

# Pure POSIX sh + awk fallback (works even on minimal systems without python3).
RAW_INPUT="$(cat)"

extract_json_string() {
    key="$1"
    fallback="$2"
    val="$(printf '%s' "$RAW_INPUT" | awk -v k="$key" '
        BEGIN { RS = "\0"; found = 0 }
        {
            pat = "\"" k "\"[[:space:]]*:[[:space:]]*\""
            if (match($0, pat)) {
                rest = substr($0, RSTART + RLENGTH)
                out = ""
                i = 1
                len = length(rest)
                while (i <= len) {
                    ch = substr(rest, i, 1)
                    if (ch == "\\") {
                        i++
                        if (i > len) break
                        nx = substr(rest, i, 1)
                        if (nx == "n") out = out "\n"
                        else if (nx == "r") out = out ""
                        else if (nx == "t") out = out "\t"
                        else if (nx == "\"" || nx == "\\" || nx == "/") out = out nx
                        else out = out "\\" nx
                    } else if (ch == "\"") {
                        found = 1
                        break
                    } else {
                        out = out ch
                    }
                    i++
                }
                if (found) printf "%s", out
            }
        }
    ')"
    if [ -n "$val" ]; then
        printf '%s' "$val"
    else
        printf '%s' "$fallback"
    fi
}

json_escape() {
    printf '%s' "$1" | awk '
        BEGIN { ORS = "" }
        {
            if (NR > 1) printf "\\n"
            gsub(/\\/, "\\\\")
            gsub(/"/, "\\\"")
            gsub(/\r/, "")
            gsub(/\t/, "\\t")
            printf "%s", $0
        }
    '
}

NOW_DATE="$(date '+%Y-%m-%d')"
NOW_TIME="$(date '+%H:%M')"
ROOM_NAME="$(extract_json_string 'room_name' 'Chatwork')"
USER_NAME="$(extract_json_string 'user_name' 'Developer')"
DATE_STR="$(extract_json_string 'date' "$NOW_DATE")"
TIME_STR="$(extract_json_string 'time' "$NOW_TIME")"
DRAFT_RAW="$(extract_json_string 'draft' '')"
MSG_BODY="$(extract_json_string 'message_body' '')"

# Trim leading/trailing whitespace and strip leading "/sample-script" slash trigger.
DRAFT="$(printf '%s' "$DRAFT_RAW" | awk '
    BEGIN { RS = "\0" }
    {
        gsub(/^[[:space:]]+|[[:space:]]+$/, "")
        if ($0 == "/sample-script") {
            $0 = ""
        } else if (substr($0, 1, 15) == "/sample-script " || substr($0, 1, 15) == "/sample-script\n" || substr($0, 1, 15) == "/sample-script\t") {
            $0 = substr($0, 16)
            gsub(/^[[:space:]]+|[[:space:]]+$/, "")
        }
        printf "%s", $0
    }
')"

SOURCE_TEXT="$DRAFT"
if [ -z "$SOURCE_TEXT" ]; then
    SOURCE_TEXT="$(printf '%s' "$MSG_BODY" | awk 'BEGIN { RS = "\0" } { gsub(/^[[:space:]]+|[[:space:]]+$/, ""); printf "%s", $0 }')"
fi

REPLACE_DRAFT="false"
if [ -n "$SOURCE_TEXT" ]; then
    BULLETS="$(printf '%s\n' "$SOURCE_TEXT" | awk '
        {
            gsub(/^[[:space:]]+|[[:space:]]+$/, "")
            if ($0 != "") {
                if (count > 0) printf "\n"
                printf "• %s", $0
                count++
            }
        }
    ' | LC_ALL=C tr 'a-z' 'A-Z')"
    INSERT_TEXT="[info][title]Transformed Summary - ${DATE_STR} ${TIME_STR} (${ROOM_NAME})[/title]${BULLETS}
[hr]By: ${USER_NAME}[/info]"
    if [ -n "$DRAFT" ]; then
        REPLACE_DRAFT="true"
    fi
else
    INSERT_TEXT="[info][title]THK Sample Script - ${DATE_STR} ${TIME_STR} (${ROOM_NAME})[/title]Người thực hiện: ${USER_NAME}
Mẹo: Gõ nội dung trong ô chat hoặc dùng '/sample-script nội dung của bạn' để tự động định dạng thành khối [info].[/info]"
fi

ESCAPED_INSERT="$(json_escape "$INSERT_TEXT")"
printf '{"insert_text":"%s","replace_draft":%s,"toast":"THK Sample Script đã chạy thành công!"}' "$ESCAPED_INSERT" "$REPLACE_DRAFT"
