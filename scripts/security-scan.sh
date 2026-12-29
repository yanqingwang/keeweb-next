#!/usr/bin/env bash
# NoteForge 安全扫描 —— 强制规则，提交/推送前必须运行并通过。
#
# 用法:
#   ./scripts/security-scan.sh            # 扫描当前工作区（含未跟踪文件）
#   ./scripts/security-scan.sh --staged   # 只扫描暂存区（pre-commit 用）
#
# 退出码 0 = 通过；1 = 发现阻断项。
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

STAGED=0
[ "${1:-}" = "--staged" ] && STAGED=1

fail=0
report() { printf '  %-52s %s\n' "$1" "$2"; [ "$2" != "OK" ] && fail=1; }

# 取要扫描的文件清单（兼容 bash 3.2，macOS 默认无 mapfile）
if [ "$STAGED" = 1 ]; then
  LIST=$(git diff --cached --name-only --diff-filter=ACMR)
else
  LIST=$(git ls-files --cached --others --exclude-standard)
fi
FILES=()
while IFS= read -r line; do
  [ -n "$line" ] && FILES+=("$line")
done <<EOF
$LIST
EOF

echo "=== NoteForge 安全扫描 (${#FILES[@]} 个文件) ==="

# 本项目的固定豁免（与上游 NoteForge 不同）：
# - plugins/signing/private-key.pem 是插件市场的签名密钥，README 明确说明
#   有意提交，好让任何人重建这个 fork 时能重新签插件；不用于其他用途。
# - app/resources/public-key*.pem 是同一签名的公钥，公开材料。
# - app/scripts/locales/*.json 的 "password": "..." 是界面翻译文案。
# - src-tauri/tests/browser_manifests.rs 里的 /Users/tester 是测试用虚构路径。
hit() {  # hit <描述> <grep 模式> [文件过滤]
  local desc="$1" pat="$2" filter="${3:-.}"
  local out
  out=$(printf '%s\n' "${FILES[@]}" \
    | grep -E "$filter" 2>/dev/null \
    | grep -v '^scripts/security-scan\.sh$' \
    | grep -v '^plugins/signing/' \
    | grep -vE '^app/scripts/locales/[^/]+\.json$' \
    | grep -vE '^src-tauri/tests/browser_manifests\.rs$' \
    | xargs -r grep -nIE "$pat" 2>/dev/null | head -5)
  if [ -n "$out" ]; then
    echo "  [命中] $desc"; echo "$out" | sed 's/^/      /'; fail=1
  else
    report "$desc" "OK"
  fi
}

hit "硬编码云/平台密钥 (AKIA/ghp_/sk-/AIza/xox)" \
    '(AKIA[0-9A-Z]{16}|ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|sk-[A-Za-z0-9]{20,}|AIza[0-9A-Za-z_-]{35}|xox[baprs]-[A-Za-z0-9-]{10,})'
hit "私钥材料 (PRIVATE KEY)" '-----BEGIN [A-Z ]*PRIVATE KEY-----'
hit "明文口令/密码字段" '"(password|passwd|secret|api_?key)"[[:space:]]*:[[:space:]]*"[^"]{4,}"' '\.(json|md|ts|tsx|js|rs|sh|ya?ml|toml|html|txt|cfg|conf|ini|properties)$'
hit "明文登录示例 (email+password 同一行)" '"email"[^,]*"[^$]+"[^}]*"password"[[:space:]]*:[[:space:]]*"[^$]' '\.(md|sh|json|ya?ml|html|txt)$'
hit "JWT / Bearer 硬编码" '(Bearer[[:space:]]+[A-Za-z0-9._-]{20,}|eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,})'
hit "本机绝对用户路径 (/Users/ 或 /home/)" '(/Users/[A-Za-z0-9._-]+|/home/[A-Za-z0-9._-]+)' '\.(py|sh|md|ts|tsx|rs|json|html|txt)$'
hit "私有/内网地址" '(192\.168\.|10\.[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}|172\.(1[6-9]|2[0-9]|3[01])\.)' '\.(py|sh|md|ts|tsx|rs|html)$'

# 敏感文件不得入库
sensitive=$(printf '%s\n' "${FILES[@]}" \
  | grep -iE '\.(p12|p7b|cer|jks|keystore|pem|key|crt|pfx|env|app|hap|har|dmg|exe|msi|deb|rpm|zst|AppImage)$' \
  | grep -v 'verify-signing' \
  | grep -vE '^plugins/signing/|^app/resources/public-key(-new)?\.pem$' | head -10)
if [ -n "$sensitive" ]; then
  echo "  [命中] 敏感文件不应入库"; echo "$sensitive" | sed 's/^/      /'; fail=1
else
  report "敏感文件未入库 (证书/安装包)" "OK"
fi

echo
if [ "$fail" = 0 ]; then
  echo "✅ 安全扫描通过"
else
  echo "❌ 安全扫描发现阻断项 —— 请修复后重试"
fi
exit $fail
