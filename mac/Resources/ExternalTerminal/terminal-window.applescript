on run argv
    set action to item 1 of argv
    tell application id "com.apple.Terminal"
        if action is "open" then
            set launchCommand to item 2 of argv
            -- With no target tab, Terminal opens a new window.
            set newTab to do script launchCommand
            set targetTTY to tty of newTab
        else
            set targetTTY to item 2 of argv
        end if
        repeat with w in windows
            repeat with t in tabs of w
                if tty of t is targetTTY then
                    set selected of t to true
                    set frontmost of w to true
                    activate
                    return ((id of w) as text) & (ASCII character 9) & targetTTY
                end if
            end repeat
        end repeat
    end tell
    return ""
end run
