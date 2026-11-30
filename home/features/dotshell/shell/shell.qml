import Quickshell
import QtQuick

// dotshell: a dot-matrix bar for Hyprland in Catppuccin Mocha.
ShellRoot {
    Variants {
        model: Quickshell.screens
        Bar {}
    }
    Toasts {}
    Launcher {}

    // Singletons load on first use; fetch the forecast now so the clock
    // dropdown has it the first time it opens.
    Component.onCompleted: Weather.refresh()
}
