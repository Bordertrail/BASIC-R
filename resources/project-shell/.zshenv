# Restore the user's startup path before reading any of their login files.
if (( ${+RUSTWORKBENCH_ORIGINAL_ZDOTDIR} )); then
    export ZDOTDIR="$RUSTWORKBENCH_ORIGINAL_ZDOTDIR"
    unset RUSTWORKBENCH_ORIGINAL_ZDOTDIR
else
    unset ZDOTDIR
fi
if [[ -r ${ZDOTDIR-$HOME}/.zshenv && ! ${ZDOTDIR-$HOME}/.zshenv -ef ${(%):-%x} ]]; then
    source -- "${ZDOTDIR-$HOME}/.zshenv"
fi
if [[ -o interactive ]]; then
    if [[ -n $GHOSTTY_RESOURCES_DIR && -r "$GHOSTTY_RESOURCES_DIR/shell-integration/zsh/ghostty-integration" ]]; then
        source -- "$GHOSTTY_RESOURCES_DIR/shell-integration/zsh/ghostty-integration"
    fi
    autoload -Uz add-zsh-hook
    function _rustworkbench_codex_setup {
        add-zsh-hook -d precmd _rustworkbench_codex_setup
        if (( ! $+aliases[codex] && ! $+functions[codex] )); then
            function codex {
                /usr/bin/env -u NO_COLOR TERM=xterm-256color COLORTERM=truecolor codex -c 'tui.status_line=["session-id","thread-name","model-with-reasoning"]' "$@"
            }
        fi
    }
    add-zsh-hook precmd _rustworkbench_codex_setup
fi
