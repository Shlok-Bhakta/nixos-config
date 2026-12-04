pragma Singleton
import Quickshell
import QtQuick

// Catppuccin Mocha plus the few knobs the shell has.
Singleton {
    readonly property color crust: "#11111b"
    readonly property color mantle: "#181825"
    readonly property color base: "#1e1e2e"
    readonly property color surface0: "#313244"
    readonly property color surface2: "#585b70"
    readonly property color overlay0: "#6c7086"
    readonly property color overlay1: "#7f849c"
    readonly property color subtext0: "#a6adc8"
    readonly property color subtext1: "#bac2de"
    readonly property color text: "#cdd6f4"
    readonly property color mauve: "#cba6f7"
    readonly property color lavender: "#b4befe"
    readonly property color pink: "#f5c2e7"
    readonly property color red: "#f38ba8"
    readonly property color peach: "#fab387"
    readonly property color yellow: "#f9e2af"
    readonly property color green: "#a6e3a1"
    readonly property color teal: "#94e2d5"
    readonly property color sky: "#89dceb"
    readonly property color blue: "#89b4fa"
    readonly property color flamingo: "#f2cdcd"
    readonly property color rosewater: "#f5e0dc"

    readonly property string font: "CaskaydiaCove Nerd Font"

    // Bloom radius in pixels. glow is what every lit dot gets; hot is the
    // current workspace and today's date.
    readonly property real glow: 3
    readonly property real hot: 8

    readonly property int barHeight: 32
    readonly property bool clock24: false
    readonly property bool fahrenheit: true

    // DOTSHELL_DEMO=1 fills every panel with sample data (for screenshots).
    readonly property bool demo: Quickshell.env("DOTSHELL_DEMO") === "1"

    // An icon that is off: dim, but still there to find.
    readonly property color off: "#6c7086"

    function a(c, alpha) {
        return Qt.rgba(c.r, c.g, c.b, alpha);
    }
}
