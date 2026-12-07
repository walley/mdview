#!/usr/bin/env bash
# Build mdview and register it as the Markdown viewer in Midnight Commander.
#
# Optional environment overrides:
#   MDVIEW_BIN_DIR  Installation directory (default: $HOME/bin)
#   MC_EXT_FILE     mc extension file (default: $XDG_CONFIG_HOME/mc/mc.ext.ini,
#                   $HOME/.config/mc/mc.ext.ini, or legacy $HOME/.mc/mc.ext.ini)

set -euo pipefail

PROJECT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="${MDVIEW_BIN_DIR:-$HOME/bin}"
BINARY="$BIN_DIR/mdview"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
if [[ -n "${MC_EXT_FILE:-}" ]]; then
    MC_EXT="$MC_EXT_FILE"
elif [[ -f "$CONFIG_HOME/mc/mc.ext.ini" || ! -f "$HOME/.mc/mc.ext.ini" ]]; then
    MC_EXT="$CONFIG_HOME/mc/mc.ext.ini"
else
    MC_EXT="$HOME/.mc/mc.ext.ini"
fi

log() {
    printf 'install.sh: %s\n' "$*"
}

# mc skips the entire extension file when any section name occurs twice.
# Refuse to touch files with unrelated duplicate sections rather than guessing
# how to merge them. Duplicate [markdown] sections are fixed below.
if command -v mc >/dev/null 2>&1 && [[ -f "$MC_EXT" ]]; then
    OTHER_DUPLICATES="$(awk '
        /^[[:space:]]*\[[^]]+\][[:space:]]*$/ {
            section = tolower($0)
            gsub(/^[[:space:]]+|[[:space:]]+$/, "", section)
            count[section]++
        }
        END {
            for (section in count) {
                if (count[section] > 1 && section != "[markdown]") {
                    print section
                }
            }
        }
    ' "$MC_EXT" | sort)"

    if [[ -n "$OTHER_DUPLICATES" ]]; then
        log "error: $MC_EXT contains duplicate sections other than [markdown]:"
        printf '%s\n' "$OTHER_DUPLICATES" >&2
        log "merge them manually before running this installer; nothing was changed"
        exit 1
    fi
fi

if ! command -v cargo >/dev/null 2>&1; then
    printf 'install.sh: error: cargo is required to build mdview\n' >&2
    exit 1
fi

log "building release binary"
cargo build --release --manifest-path "$PROJECT_DIR/Cargo.toml"

install -d -m 755 -- "$BIN_DIR"
install -m 755 -- "$PROJECT_DIR/target/release/mdview" "$BINARY"
"$BINARY" --help >/dev/null
log "installed $BINARY"

if ! command -v mc >/dev/null 2>&1; then
    log "warning: mc is not installed; skipped Midnight Commander configuration"
    exit 0
fi

install -d -m 700 -- "$(dirname -- "$MC_EXT")"
TMP_CONFIG="$(mktemp "$(dirname -- "$MC_EXT")/.mc.ext.ini.mdview.XXXXXX")"
trap 'rm -f -- "$TMP_CONFIG"' EXIT

if [[ -f "$MC_EXT" ]]; then
    # mc skips the entire extension file when a section name occurs twice.
    # Replace every [markdown] section with one canonical section at the
    # position of the first one, and remove all later [markdown] sections.
    awk -v binary="$BINARY" '
        function print_markdown_section() {
            print "[markdown]"
            print "Shell=.md"
            print "ShellIgnoreCase=true"
            print "Regex=\\.mk?d$"
            print "RegexIgnoreCase=true"
            print "Open=" binary " %f"
            print "View=%view{ascii} " binary " %f"
            print ""
        }

        /^[[:space:]]*\[/ {
            in_markdown = (tolower($0) ~ /^[[:space:]]*\[markdown\][[:space:]]*$/)
            if (in_markdown) {
                if (!written) {
                    print_markdown_section()
                    written = 1
                }
                next
            }
        }

        {
            if (!in_markdown) {
                print
            }
        }

        END {
            if (!written) {
                print ""
                print_markdown_section()
            }
        }
    ' "$MC_EXT" >"$TMP_CONFIG"
else
    cat >"$TMP_CONFIG" <<EOF
[mc.ext.ini]
Version=4.0

[markdown]
Shell=.md
ShellIgnoreCase=true
Regex=\\.mk?d$
RegexIgnoreCase=true
Open=$BINARY %f
View=%view{ascii} $BINARY %f
EOF
fi

# Any remaining duplicate section would still make mc ignore the whole file.
# Do not guess how to merge unrelated sections; report them instead.
DUPLICATES="$(awk '
    /^[[:space:]]*\[[^]]+\][[:space:]]*$/ {
        section = tolower($0)
        gsub(/^[[:space:]]+|[[:space:]]+$/, "", section)
        count[section]++
    }
    END {
        for (section in count) {
            if (count[section] > 1) {
                print section
            }
        }
    }
' "$TMP_CONFIG" | sort)"

if [[ -n "$DUPLICATES" ]]; then
    log "error: duplicate sections remain in $MC_EXT:"
    printf '%s\n' "$DUPLICATES" >&2
    log "mc ignores mc.ext.ini when it contains duplicate sections; merge them manually"
    exit 1
fi

if [[ -f "$MC_EXT" ]] && cmp -s -- "$MC_EXT" "$TMP_CONFIG"; then
    log "Midnight Commander configuration is already up to date"
else
    if [[ -f "$MC_EXT" ]]; then
        BACKUP="$MC_EXT.bak.$(date +%Y%m%d%H%M%S).$$"
        cp -a -- "$MC_EXT" "$BACKUP"
        chmod --reference="$MC_EXT" "$TMP_CONFIG"
        log "backed up $MC_EXT to $BACKUP"
    fi
    mv -- "$TMP_CONFIG" "$MC_EXT"
    log "configured Markdown viewing in $MC_EXT"
fi

trap - EXIT
log "done: select a .md/.mkd file in mc and press F3 (F8 toggles raw view)"

case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *)
        log "note: $BIN_DIR is not in PATH; mc uses the absolute path, but add it to PATH for shell use"
        ;;
esac
