on run argv
    set action to item 1 of argv
    tell application id "com.googlecode.iterm2"
        if action is "open" then
            set launchCommand to item 2 of argv
            set targetWindow to create window with default profile command launchCommand
            tell targetWindow to select
            activate
            return ((id of targetWindow) as text) & (ASCII character 9) & (unique ID of current session of targetWindow)
        end if
        set targetTTY to item 2 of argv
        set targetSession to item 4 of argv
        repeat with w in windows
            repeat with t in tabs of w
                repeat with s in sessions of t
                    if (tty of s is targetTTY) and (targetSession is "" or unique ID of s is targetSession) then
                        tell w to select
                        tell t to select
                        tell s to select
                        activate
                        return ((id of w) as text) & (ASCII character 9) & (unique ID of s)
                    end if
                end repeat
            end repeat
        end repeat
    end tell
    return ""
end run
