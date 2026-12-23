# amux puts this directory first in XDG_DATA_DIRS so fish loads this file.
# Put XDG_DATA_DIRS back, then tell the terminal where each prompt and
# command starts and ends (OSC 133) and which folder the shell is in (OSC 7).
if set -q AMUX_FISH_XDG_DATA_DIRS
    if test -n "$AMUX_FISH_XDG_DATA_DIRS"
        set -gx XDG_DATA_DIRS $AMUX_FISH_XDG_DATA_DIRS
    else
        set -e XDG_DATA_DIRS
    end
    set -e AMUX_FISH_XDG_DATA_DIRS
end

status is-interactive; or exit 0
set -q __amux_integrated; and exit 0
set -g __amux_integrated 1

function __amux_prompt_start --on-event fish_prompt
    set -l ret $status
    if set -q __amux_ran
        printf '\e]133;D;%s\a' $ret
        set -e __amux_ran
    end
    # Fish draws its whole prompt again after a resize.
    printf '\e]133;A;redraw=1\a'
    printf '\e]7;file://%s%s\a' (prompt_hostname) (string escape --style=url -- $PWD)
    # The prompt is defined after this file is read: wrap it once, so the
    # command line's start is marked after whatever it prints.
    if not functions -q __amux_prompt
        functions -c fish_prompt __amux_prompt
        function fish_prompt
            __amux_prompt
            printf '\e]133;B\a'
        end
    end
end

function __amux_preexec --on-event fish_preexec
    set -g __amux_ran 1
    printf '\e]133;C;cmdline_url=%s\a' (string escape --style=url -- "$argv")
end
