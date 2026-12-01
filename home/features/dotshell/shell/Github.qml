pragma Singleton
import Quickshell
import Quickshell.Io
import QtQuick
import "Emblems.js" as Emblems

// The last year of GitHub contributions, asked for through the `gh`
// command with whatever account it is logged in to. Without `gh`, or
// logged out, there is simply nothing to show.
Singleton {
    id: root

    // Contributions in the year, and one string of levels (0-4) per week,
    // oldest first, Sunday first.
    property int total: 0
    property var weeks: []
    readonly property bool known: weeks.length > 0
    property real fetchedAt: 0

    function _read(line) {
        const gap = line.indexOf(" ");
        if (gap < 1 || !/^\d+ [0-4,]+$/.test(line.trim()))
            return false;
        total = Number(line.slice(0, gap));
        weeks = line.slice(gap + 1).trim().split(",");
        return true;
    }

    // Shown at once from the last answer, then brought up to date.
    FileView {
        id: file
        path: Quickshell.statePath("github.txt")
        printErrors: false
        onLoaded: root.known || root._read(text())
    }

    // Called whenever something that shows the graph appears.
    function refresh() {
        if (Theme.demo || fetch.running || Date.now() - fetchedAt < 30 * 60 * 1000)
            return;
        fetch.running = true;
    }
    Process {
        id: fetch
        command: ["gh", "api", "graphql", "-f", "query={viewer{contributionsCollection{contributionCalendar{totalContributions weeks{contributionDays{contributionLevel}}}}}}", "--jq", '.data.viewer.contributionsCollection.contributionCalendar | "\\(.totalContributions) " + ([.weeks[] | [.contributionDays[].contributionLevel | {NONE:"0",FIRST_QUARTILE:"1",SECOND_QUARTILE:"2",THIRD_QUARTILE:"3",FOURTH_QUARTILE:"4"}[.]] | join("")] | join(","))']
        stdout: StdioCollector {
            onStreamFinished: {
                // A failure waits out the half hour like a success does.
                root.fetchedAt = Date.now();
                if (root._read(text.trim()))
                    file.setText(text.trim());
            }
        }
    }

    Component.onCompleted: {
        if (!Theme.demo)
            return;
        const out = [];
        for (let w = 0; w < 53; w++) {
            let week = "";
            for (let d = 0; d < (w === 52 ? 2 : 7); d++) {
                const r = Emblems.hash("gh" + w + "." + d) % 100;
                week += r < 38 ? 0 : r < 62 ? 1 : r < 80 ? 2 : r < 93 ? 3 : 4;
            }
            out.push(week);
        }
        weeks = out;
        total = 2054;
    }
}
