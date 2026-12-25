# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Stefan Stark
#
# Bash completion for Podoxide (`pods`), backed by offline `pods __complete`.

_pods_completions() {
    local cword words index pods_bin comp_opts item words_attributes
    unset -v cword words index pods_bin comp_opts item words_attributes
    cword="${COMP_CWORD:-0}"
    local -a words=()
    index=0
    pods_bin=""
    comp_opts=""
    item=""
    words_attributes=""
    COMPREPLY=()

    case "$cword" in
        ''|0*|*[!0123456789]*) return 0 ;;
    esac
    (( ${#cword} <= 9 )) || return 0
    [[ -v 'COMP_WORDS[0]' ]] || return 0
    words_attributes="${COMP_WORDS@a}"
    [[ "$words_attributes" != "${words_attributes#*a}" ]] || return 0

    while (( index < ${#COMP_WORDS[@]} )); do
        [[ -n "${COMP_WORDS[$index]+x}" ]] || return 0
        words+=("${COMP_WORDS[$index]}")
        index=$((index + 1))
    done
    (( cword < ${#words[@]} )) || return 0

    pods_bin="${words[0]}"
    if [[ "$pods_bin" == */* ]]; then
        [[ -f "$pods_bin" && -x "$pods_bin" ]] || pods_bin=""
    else
        pods_bin="$(type -P -- "$pods_bin" 2>/dev/null || true)"
    fi
    if [[ -z "$pods_bin" ]]; then
        pods_bin="$(type -P -- pods 2>/dev/null || true)"
        [[ -n "$pods_bin" ]] || return 0
    fi

    {
        IFS= read -r -d '' comp_opts || return 0
        while IFS= read -r -d '' item; do
            COMPREPLY+=("$item")
        done
    } < <(command -- "$pods_bin" __complete "$cword" -- "${words[@]}" 2>/dev/null)

    if [[ "$comp_opts" == *filenames* ]]; then
        compopt -o filenames 2>/dev/null || true
    fi
    if [[ "$comp_opts" == *nospace* ]]; then
        compopt -o nospace 2>/dev/null || true
    fi
}

complete -F _pods_completions pods ./pods
