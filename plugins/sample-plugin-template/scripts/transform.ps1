# THK-Chat External Script Hook Sample (PowerShell)
# -----------------------------------------------------------------------------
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

$ErrorActionPreference = 'Stop'

# Force UTF-8 (no BOM) on stdin/stdout so Vietnamese & Japanese text never mangles on PS 5.1.
$utf8NoBom = [System.Text.UTF8Encoding]::new($false)
[Console]::InputEncoding  = $utf8NoBom
[Console]::OutputEncoding = $utf8NoBom
$OutputEncoding           = $utf8NoBom

function Get-FieldValue {
    param(
        $Obj,
        [string]$Name,
        [string]$Fallback = ''
    )
    if ($null -ne $Obj -and $Obj.PSObject.Properties.Match($Name).Count -gt 0) {
        $val = $Obj.$Name
        if ($null -ne $val) {
            return [string]$val
        }
    }
    return $Fallback
}

try {
    $rawInput = [Console]::In.ReadToEnd()
    $ctx = $null
    if (-not [string]::IsNullOrWhiteSpace($rawInput)) {
        $ctx = $rawInput | ConvertFrom-Json
    }

    $roomName = Get-FieldValue $ctx 'room_name' 'Chatwork'
    $userName = Get-FieldValue $ctx 'user_name' 'Developer'
    $dateStr  = Get-FieldValue $ctx 'date' (Get-Date -Format 'yyyy-MM-dd')
    $timeStr  = Get-FieldValue $ctx 'time' (Get-Date -Format 'HH:mm')
    $draft    = (Get-FieldValue $ctx 'draft' '').Trim()
    $msgBody  = (Get-FieldValue $ctx 'message_body' '').Trim()

    # Strip leading "/sample-script" trigger if invoked as a slash command.
    if ($draft -match '^/sample-script\b(.*)$') {
        $draft = $Matches[1].Trim()
    }

    $sourceText = if (-not [string]::IsNullOrWhiteSpace($draft)) {
        $draft
    } elseif (-not [string]::IsNullOrWhiteSpace($msgBody)) {
        $msgBody
    } else {
        ''
    }

    $replaceDraft = $false
    if (-not [string]::IsNullOrWhiteSpace($sourceText)) {
        $lines = @($sourceText -split "`r?`n" | ForEach-Object { $_.Trim() } | Where-Object { $_ -ne '' })
        $bullets = ($lines | ForEach-Object { "• " + $_.ToUpperInvariant() }) -join "`n"
        $insertText = "[info][title]Transformed Summary - $dateStr $timeStr ($roomName)[/title]$bullets`n[hr]By: $userName[/info]"
        $replaceDraft = -not [string]::IsNullOrWhiteSpace($draft)
    } else {
        $insertText = "[info][title]THK Sample Script - $dateStr $timeStr ($roomName)[/title]Người thực hiện: $userName`nMẹo: Gõ nội dung trong ô chat hoặc dùng '/sample-script nội dung của bạn' để tự động định dạng thành khối [info].[/info]"
    }

    $result = [ordered]@{
        insert_text   = $insertText
        replace_draft = $replaceDraft
        toast         = 'THK Sample Script đã chạy thành công!'
    }

    $jsonOut = $result | ConvertTo-Json -Depth 4 -Compress
    [Console]::Out.Write($jsonOut)
}
catch {
    $errResult = [ordered]@{
        toast = "THK Sample Script lỗi: $($_.Exception.Message)"
    }
    $errJson = $errResult | ConvertTo-Json -Depth 3 -Compress
    [Console]::Out.Write($errJson)
    exit 1
}
