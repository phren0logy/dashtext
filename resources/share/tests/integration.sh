#!/usr/bin/env bash
# Run from the project root with a built Dashtext binary.
set -euo pipefail
umask 077
export DASHTEXT_SYNC_OFF=1
bin=$(realpath "${DASHTEXT_BIN:-target/release-fast/dashtext}")
share=$(realpath "${DASHTEXT_SHARE:-resources/share/dashtext-share}")
[[ -x $bin && -x $share ]]
sandbox=$(mktemp -d)
trap 'rm -rf -- "$sandbox"' EXIT
export HOME=$sandbox XDG_RUNTIME_DIR=$sandbox/run XDG_DATA_HOME=$sandbox/data
export XDG_CONFIG_HOME=$sandbox/config XDG_STATE_HOME=$sandbox/state
mkdir "$sandbox/bin" "$XDG_RUNTIME_DIR"
ln -s "$bin" "$sandbox/bin/dashtext"
cat >"$sandbox/bin/notify-send" <<'END'
#!/bin/sh
echo "$*" >>"$HOME/notifications"
END
chmod +x "$sandbox/bin/notify-send"
export PATH="$sandbox/bin:$PATH"
cd "$sandbox"
db=$XDG_DATA_HOME/dashtext/library.db
sql() { sqlite3 -readonly "$db" "$1"; }
printf 'Draft β  \n\n' >original
"$share" --tee --flag --tags 'reading,work/today' <original >output
cmp original output
[[ $(sql 'SELECT hex(content) FROM drafts') == "$(sql "SELECT hex(readfile('original'))")" ]]
[[ $(sql 'SELECT flagged FROM drafts') == 1 ]]
[[ $(sql 'SELECT count(*) FROM draft_tags') == 2 ]]
if compgen -G "$XDG_RUNTIME_DIR/dashtext-share.*" >/dev/null; then exit 1; fi
printf 'first' >'a file.md'
printf 'second' >'--flag'
"$share" --notify -- 'a file.md' '--flag' >ids
[[ ! -s ids ]]
grep -q 'Saved 2 drafts' notifications
[[ $(sql "SELECT count(*) FROM drafts WHERE content IN ('first','second') AND flagged=0") == 2 ]]
printf 'stdin' | "$share" >ids
[[ $(cat ids) == "$(sql "SELECT id FROM drafts WHERE content='stdin'")" ]]
if "$share" -- 'a file.md' missing 2>/dev/null; then exit 1; fi
if printf ' \n' | "$share" --tee >output 2>/dev/null; then exit 1; fi
if printf '\xff' | "$share" 2>/dev/null; then exit 1; fi
if "$share" --tee -- 'a file.md' 2>/dev/null; then exit 1; fi
[[ $(sql 'SELECT count(*) FROM drafts') == 4 ]]
for option in --tee --flag --tags=work; do
    if "$share" --review "$option" <original 2>/dev/null; then exit 1; fi
done
if "$share" --review -- original 2>/dev/null; then exit 1; fi
if "$share" --review < /dev/null 2>/dev/null; then exit 1; fi
echo 'Linux sharing and pipeline checks passed.'
