#!/bin/sh
# The macOS application's `panda` command (crates/panda-app/bin/panda;
# DESIGN, "The panda command"), run here as far as Linux can: in a
# made-up bundle whose name has a space, a quote and a non-ASCII letter,
# reached through a chain of links (relative and absolute) from a folder
# on the PATH, with a fake `open` first on the PATH that writes down its
# arguments, and a fake `plutil`. What `open -a` then does is the Mac's
# to check.
#
#     sh scripts/panda-command-test.sh      (scripts/ci-local's test stage)
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

app="$tmp/Apps here/Pan'da é.app"
mkdir -p "$app/Contents/Resources/bin" "$tmp/fake" "$tmp/links/one" "$tmp/links/two" "$tmp/on path"
cp "$repo/crates/panda-app/bin/panda" "$app/Contents/Resources/bin/panda"
chmod 755 "$app/Contents/Resources/bin/panda"
printf '<plist/>\n' >"$app/Contents/Info.plist"
# a link on the PATH -> a relative link -> an absolute link -> the script
ln -s "$app/Contents/Resources/bin/panda" "$tmp/links/two/abs"
ln -s ../two/abs "$tmp/links/one/rel"
ln -s ../links/one/rel "$tmp/on path/panda"

# the fake `open`: each argument on a line of its own, then "--end"
cat >"$tmp/fake/open" <<'EOF'
#!/bin/sh
for a in "$@"; do printf '%s\n' "$a"; done >>"$OPEN_LOG"
printf -- '--end\n' >>"$OPEN_LOG"
EOF
cat >"$tmp/fake/plutil" <<'EOF'
#!/bin/sh
[ "$1 $2 $3 $4 $5" = "-extract CFBundleShortVersionString raw -o -" ] || exit 9
[ -f "$6" ] || exit 8
printf '0.1.0\n'
EOF
chmod 755 "$tmp/fake/open" "$tmp/fake/plutil"
PATH="$tmp/fake:$tmp/on path:$PATH"
OPEN_LOG="$tmp/open.log"
export PATH OPEN_LOG

# the library and its notes, with names a shell gets wrong when unquoted
lib="$tmp/My library"
mkdir -p "$lib/sub dir" "$lib/-dash" "$lib/naïve 日本"
printf 'a\n' >"$lib/note one.md"
printf 'a\n' >"$lib/-n.md"
printf 'a\n' >"$lib/it's \"quoted\".md"
printf 'a\n' >"$lib/naïve 日本/ünï.md"
real_app=$(cd -P "$app" && pwd)

failed=0
pass=0
fail() {
    printf 'FAIL: %s\n' "$1" >&2
    failed=$((failed + 1))
}
# check NAME STATUS EXPECTED-OPEN-LOG -- COMMAND... (run in $lib); the
# expected log is the lines `open` was given, or "" for no call at all
check() {
    name=$1 want=$2 log=$3
    shift 4
    rm -f "$OPEN_LOG"
    status=0
    (cd "$lib" && "$@") >"$tmp/out" 2>"$tmp/err" || status=$?
    if [ "$status" != "$want" ]; then
        fail "$name: status $status, not $want ($(cat "$tmp/err"))"
        return
    fi
    if [ -z "$log" ]; then
        if [ -e "$OPEN_LOG" ]; then
            fail "$name: open was called: $(cat "$OPEN_LOG")"
            return
        fi
    else
        if [ "$(cat "$OPEN_LOG" 2>/dev/null)" != "$log" ]; then
            fail "$name: open was given
$(cat "$OPEN_LOG" 2>/dev/null)
not
$log"
            return
        fi
    fi
    pass=$((pass + 1))
}
nl='
'
opened() {
    out="-a$nl$real_app"
    for p in "$@"; do out="$out$nl$p"; done
    printf '%s\n--end' "$out"
}

check 'panda .' 0 "$(opened "$lib")" -- panda .
check 'panda ./' 0 "$(opened "$lib")" -- panda ./
check 'panda alone' 0 "$(opened)" -- panda
check 'a folder by a relative name' 0 "$(opened "$lib/sub dir")" -- panda 'sub dir'
check 'a folder through ..' 0 "$(opened "$lib/sub dir")" -- panda 'naïve 日本/../sub dir/.'
check 'a note' 0 "$(opened "$lib/note one.md")" -- panda 'note one.md'
check 'a note by ./ and ..' 0 "$(opened "$lib/note one.md")" -- panda './sub dir/../note one.md'
check 'a note in a non-ASCII folder' 0 "$(opened "$lib/naïve 日本/ünï.md")" -- panda 'naïve 日本/ünï.md'
check 'a quoted name' 0 "$(opened "$lib/it's \"quoted\".md")" -- panda "it's \"quoted\".md"
check 'an absolute path' 0 "$(opened "$lib/note one.md")" -- panda "$lib/note one.md"
check 'several' 0 "$(opened "$lib" "$lib/note one.md" "$lib/sub dir")" -- panda . 'note one.md' 'sub dir/'
check '-- then a leading dash' 0 "$(opened "$lib/-n.md" "$lib/-dash")" -- panda -- -n.md -dash
check 'a leading dash by ./' 0 "$(opened "$lib/-n.md")" -- panda ./-n.md
check 'open PATH as PATH' 0 "$(opened "$lib/note one.md")" -- panda open 'note one.md'
check 'serve is the server build' 2 '' -- panda serve .
check 'an unknown option' 2 '' -- panda -n.md
check 'an unknown long option' 2 '' -- panda --wait .
check 'standard input' 2 '' -- panda -
check 'a missing path' 1 '' -- panda 'not here.md'
check 'one of several missing' 1 '' -- panda . 'not here' 'note one.md'
check 'an empty path' 1 '' -- panda ''
check '--help' 0 '' -- panda --help
grep -q '^usage: panda' "$tmp/out" || fail '--help: no usage'
check '--version' 0 '' -- panda --version
[ "$(cat "$tmp/out")" = 'Panda 0.1.0' ] || fail "--version said $(cat "$tmp/out")"
check 'by sh and a relative name' 0 "$(opened "$lib/note one.md")" -- sh "../on path/panda" 'note one.md'
# what is said: the path as given, on standard error
check 'the missing path said' 1 '' -- panda 'gone ü.md'
grep -q "^panda: gone ü.md is not there.$" "$tmp/err" || fail "the missing path: $(cat "$tmp/err")"
# --install: the link made, kept, a Panda's replaced; anything else
# left without a terminal (status 1); nothing after it
mkdir -p "$tmp/home"
check '--install' 0 '' -- env HOME="$tmp/home" panda --install </dev/null
[ "$(readlink "$tmp/home/.local/bin/panda")" = "$real_app/Contents/Resources/bin/panda" ] || fail "--install: the link is $(readlink "$tmp/home/.local/bin/panda")"
check '--install again' 0 '' -- env HOME="$tmp/home" panda --install </dev/null
ln -sfn "/Old place/Panda.app/Contents/Resources/bin/panda" "$tmp/home/.local/bin/panda"
check '--install over a Panda moved' 0 '' -- env HOME="$tmp/home" panda --install </dev/null
[ "$(readlink "$tmp/home/.local/bin/panda")" = "$real_app/Contents/Resources/bin/panda" ] || fail "--install over a Panda: $(readlink "$tmp/home/.local/bin/panda")"
rm "$tmp/home/.local/bin/panda"
printf 'server build\n' >"$tmp/home/.local/bin/panda"
check '--install over another program' 1 '' -- env HOME="$tmp/home" panda --install </dev/null
[ "$(cat "$tmp/home/.local/bin/panda")" = 'server build' ] || fail '--install replaced another program'
check '--install with a path' 2 '' -- env HOME="$tmp/home" panda --install .
# a copy outside any application
mkdir -p "$tmp/loose"
cp "$repo/crates/panda-app/bin/panda" "$tmp/loose/panda"
check 'outside an application' 1 '' -- sh "$tmp/loose/panda" .

if [ "$failed" -gt 0 ]; then
    printf 'panda command: %s failed, %s passed\n' "$failed" "$pass" >&2
    exit 1
fi
printf 'panda command: %s cases passed\n' "$pass"
