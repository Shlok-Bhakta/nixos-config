import Quickshell
import QtQuick

// The lock screen on its own: `qs -p <this file>`, started by dotshell-lock.
// It locks at once and quits when unlocked. It runs apart from the bar so a
// crash in either can't take the other down, and it starts in a blink.
ShellRoot {
    Lock {}
}
