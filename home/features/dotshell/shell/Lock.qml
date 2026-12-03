import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Services.Pam
import QtQuick

// Session lock: password and fingerprint at the same time. Password checks go
// through the "dotshell" PAM service; the fingerprint through
// "dotshell-fingerprint", only where that service exists.
Scope {
    id: root

    property string typed: ""
    property bool checking: false
    // Bumped on every wrong password; faces shake on change.
    property int misses: 0
    property bool leaving: false
    // off | ready | miss | done
    property string finger: "off"
    // There is a reader (its PAM service exists).
    property bool hasFinger: false
    property bool caps: false
    // A wrong password, while its dots are still red.
    readonly property bool wrong: clear.running

    readonly property string wallpaper: Quickshell.env("DOTSHELL_WALL") || Quickshell.env("HOME") + "/.config/hypr/wallpaper.gif"
    // dotshell-lock waits for this file to know the lock really holds.
    readonly property string marker: (Quickshell.env("XDG_RUNTIME_DIR") || "/tmp") + "/dotshell-locked"

    function key(event) {
        event.accepted = true;
        if (leaving || checking)
            return;
        const k = event.key;
        if (k === Qt.Key_Return || k === Qt.Key_Enter)
            submit();
        else if (k === Qt.Key_Backspace)
            typed = event.modifiers & Qt.ControlModifier ? "" : typed.slice(0, -1);
        else if (k === Qt.Key_Escape)
            typed = "";
        else if (event.text.length > 0 && event.text.charCodeAt(0) >= 32 && event.text.charCodeAt(0) !== 127 && !(event.modifiers & (Qt.ControlModifier | Qt.AltModifier)))
            typed += event.text;
        if (!capsProbe.running)
            capsProbe.running = true;
    }

    function submit() {
        if (typed === "")
            return;
        checking = true;
        pass.answered = false;
        if (!pass.start())
            settle(false);
    }

    // The end of a password check.
    function settle(ok) {
        if (!checking)
            return;
        checking = false;
        if (ok) {
            unlock();
        } else {
            misses++;
            clear.restart();
        }
    }

    function unlock() {
        if (leaving)
            return;
        leaving = true;
        typed = "";
        fingerRetry.stop();
        if (fp.active)
            fp.abort();
        if (pass.active)
            pass.abort();
        // Let the faces fade, then hand the session back.
        bye.start();
    }

    function listen() {
        if (leaving)
            return;
        finger = "ready";
        if (!fp.start())
            finger = "off";
    }

    Timer {
        id: clear
        interval: 420
        onTriggered: root.typed = ""
    }

    Timer {
        id: bye
        interval: 200
        onTriggered: {
            lock.locked = false;
            Qt.quit();
        }
    }

    WlSessionLock {
        id: lock
        locked: true
        onSecureChanged: {
            if (!secure)
                return;
            Quickshell.execDetached(["touch", root.marker]);
            fingerProbe.running = true;
        }

        WlSessionLockSurface {
            color: Theme.crust
            LockFace {
                anchors.fill: parent
                lock: root
            }
        }
    }

    PamContext {
        id: pass
        property bool answered: false
        config: "dotshell"
        onPamMessage: {
            if (!responseRequired)
                return;
            // One prompt, one answer. A second prompt (an expired password,
            // say) is beyond a lock screen: count it as a miss.
            if (answered) {
                abort();
                root.settle(false);
                return;
            }
            answered = true;
            respond(root.typed);
        }
        onCompleted: result => root.settle(result === PamResult.Success)
        onError: () => root.settle(false)
    }

    // Fingerprint: listens the whole time the screen is locked.
    property int fingerErrors: 0

    Process {
        id: fingerProbe
        command: ["test", "-e", "/etc/pam.d/dotshell-fingerprint"]
        onExited: code => {
            if (code !== 0)
                return;
            root.hasFinger = true;
            root.listen();
        }
    }

    PamContext {
        id: fp
        config: "dotshell-fingerprint"
        onPamMessage: {
            if (responseRequired)
                abort();
            else if (messageIsError) {
                root.finger = "miss";
                fingerCalm.restart();
            }
        }
        onCompleted: result => {
            if (root.leaving)
                return;
            if (result === PamResult.Success) {
                root.finger = "done";
                root.unlock();
            } else if (result !== PamResult.Error) {
                // No match: listen again. Errors are counted in onError.
                root.finger = "miss";
                fingerRetry.restart();
            }
        }
        // The reader itself failing: try a few times, then leave it to the password.
        onError: () => {
            if (root.leaving)
                return;
            root.fingerErrors++;
            root.finger = "off";
            if (root.fingerErrors < 5)
                fingerRetry.restart();
        }
    }

    Timer {
        id: fingerCalm
        interval: 700
        onTriggered: if (root.finger === "miss" && fp.active) root.finger = "ready"
    }

    Timer {
        id: fingerRetry
        interval: 1500
        onTriggered: root.listen()
    }

    // Caps Lock, read from Hyprland after each key.
    Process {
        id: capsProbe
        command: ["hyprctl", "devices", "-j"]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    root.caps = JSON.parse(text).keyboards.some(k => k.capsLock);
                } catch (e) {
                    root.caps = false;
                }
            }
        }
    }
}
