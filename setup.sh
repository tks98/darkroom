#!/bin/bash
# Build darkroom (pure Rust), optionally link the agent skill, fetch models, and run `darkroom doctor`.
# Safe to run again; it only creates or updates what is missing.
set -euo pipefail

usage() {
    cat <<'USAGE'
usage: ./setup.sh [--skill-dir DIR]... [--no-skill] [--replace-skill] [--no-tools] [--starnet-dir DIR] [--offline]

  --skill-dir DIR     link skill/ as DIR/darkroom: the skills folder of your agent
                      (repeatable; default: ~/.claude/skills)
  --no-skill          do not link the skill anywhere
  --replace-skill     if DIR/darkroom already links to another darkroom checkout, point it
                      at this one (without this flag such a link is left alone)
  --no-tools          skip downloading AI models & SPCC database; only run `darkroom doctor`
  --starnet-dir DIR   passed to `darkroom doctor` (else $DARKROOM_STARNET_DIR)
  --offline           no downloads: build with `cargo --offline` and skip fetching models
USAGE
}

skill=1
replace_skill=0
tools=1
offline=0
orig_pwd="$(pwd)"
skill_dirs=()
doctor_args=()

expand_dir() {
    local d="$1"
    # shellcheck disable=SC2088  # the "~/"* pattern matches a literal "~/" typed by the user
    case "$d" in
        "~") d="$HOME" ;;
        "~/"*) d="$HOME/${d#\~/}" ;;
        /*) ;;
        *) d="$orig_pwd/$d" ;;
    esac
    printf '%s' "$d"
}

while [ $# -gt 0 ]; do
    case "$1" in
        --no-skill) skill=0 ;;
        --replace-skill) replace_skill=1 ;;
        --no-tools) tools=0 ;;
        --skill-dir)
            [ $# -ge 2 ] && [ -n "$2" ] || { echo "setup: --skill-dir needs a directory" >&2; exit 2; }
            skill_dirs+=("$(expand_dir "$2")"); shift ;;
        --skill-dir=*)
            val="${1#*=}"
            [ -n "$val" ] || { echo "setup: --skill-dir needs a directory" >&2; exit 2; }
            skill_dirs+=("$(expand_dir "$val")") ;;
        --offline) offline=1 ;;
        --starnet-dir)
            [ $# -ge 2 ] && [ -n "$2" ] || { echo "setup: --starnet-dir needs a directory" >&2; exit 2; }
            doctor_args+=("--starnet-dir" "$(expand_dir "$2")"); shift ;;
        --starnet-dir=*)
            val="${1#*=}"
            [ -n "$val" ] || { echo "setup: --starnet-dir needs a directory" >&2; exit 2; }
            doctor_args+=("--starnet-dir" "$(expand_dir "$val")") ;;
        -h|--help) usage; exit 0 ;;
        *) echo "setup: unknown option $1" >&2; usage >&2; exit 2 ;;
    esac
    shift
done

CDPATH='' cd -- "$(dirname -- "$0")" || exit 1
repo="$(pwd -P)"

# 1. Build the release binary
if ! command -v cargo >/dev/null 2>&1; then
    echo "setup: cargo not found; install Rust (>= 1.86) from https://rustup.rs" >&2
    exit 1
fi
echo "== building darkroom (release)"
if [ "$offline" -eq 1 ]; then
    cargo build --release --offline
else
    cargo build --release
fi
bin="$repo/target/release/darkroom"

# 2. Agent skill link(s)
if [ "$skill" -eq 0 ]; then
    echo "== skill link skipped (--no-skill)"
elif [ ! -f skill/SKILL.md ]; then
    echo "== no skill/SKILL.md in this checkout; nothing to link"
else
    [ ${#skill_dirs[@]} -gt 0 ] || skill_dirs=("$HOME/.claude/skills")
    for d in "${skill_dirs[@]}"; do
        dest="$d/darkroom"
        if [ -L "$dest" ]; then
            now="$(readlink -- "$dest")"
            if [ -d "$dest" ] && [ "$(CDPATH='' cd -- "$dest" && pwd -P)" = "$repo/skill" ]; then
                echo "== $dest already links to this checkout"
            elif [ "$replace_skill" -eq 1 ]; then
                ln -sfn -- "$repo/skill" "$dest"
                echo "== relinked $dest -> $repo/skill (it pointed to $now; --replace-skill)"
            else
                what="another checkout"
                [ -e "$dest" ] || what="a folder that no longer exists"
                echo "== $dest links to $what ($now); left untouched."
                echo "   Run setup again with --replace-skill to link it to this checkout instead."
            fi
        elif [ -e "$dest" ]; then
            echo "== $dest exists and is not a symlink; left untouched"
        else
            mkdir -p -- "$d"
            ln -s -- "$repo/skill" "$dest"
            echo "== linked $dest -> $repo/skill"
        fi
    done
fi

# 3. Fetch ONNX models + SPCC database (optional) and run doctor
rc=0
if [ "$tools" -eq 1 ] && [ "$offline" -eq 0 ]; then
    echo "== fetching AI models and SPCC database"
    "$bin" fetch-models || rc=$?
fi

echo "== darkroom doctor"
"$bin" doctor ${doctor_args[@]+"${doctor_args[@]}"} || rc=$?

echo
echo "Binary built at: $bin"
echo "Add to PATH or install with:  cargo install --path ."
exit "$rc"
