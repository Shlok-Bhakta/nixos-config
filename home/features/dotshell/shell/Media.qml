pragma Singleton
import Quickshell
import Quickshell.Services.Mpris
import QtQuick

// The player the bar talks to: whatever is playing, else the first one.
Singleton {
    id: root

    readonly property var players: Mpris.players.values
    readonly property MprisPlayer player: players.find(p => p.isPlaying) ?? players[0] ?? null

    readonly property bool has: Theme.demo || player !== null
    readonly property string title: Theme.demo ? "Night Drive" : (player?.trackTitle ?? "")
    readonly property string artist: Theme.demo ? "Low Tide Radio" : (player?.trackArtist ?? "")
    readonly property string album: Theme.demo ? "Harbour Lights" : (player?.trackAlbum ?? "")
    readonly property string app: Theme.demo ? "Spotify" : (player?.identity ?? "")
    readonly property bool playing: Theme.demo || (player?.isPlaying ?? false)
    readonly property real length: Theme.demo ? 238 : (player?.length ?? 0)
    readonly property real position: Theme.demo ? 102 : (player?.position ?? 0)

    function toggle() {
        if (player?.canTogglePlaying)
            player.togglePlaying();
    }
    function next() {
        if (player?.canGoNext)
            player.next();
    }
    function previous() {
        if (player?.canGoPrevious)
            player.previous();
    }
    function seek(fraction) {
        if (player?.canSeek && length > 0)
            player.position = fraction * length;
    }
    // Players do not announce position; ask while something is watching.
    function poll() {
        if (player)
            player.positionChanged();
    }
}
