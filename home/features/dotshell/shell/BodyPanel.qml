import QtQuick
import QtQuick.Layouts

// Today's food and steps, and how the last four weeks went.
Panel {
    id: root

    onShowingChanged: Body.watchers += showing ? 1 : -1
    Component.onDestruction: if (showing) Body.watchers--

    readonly property var kcal: Body.of("kcal")
    readonly property bool over: kcal.have > kcal.want && kcal.want > 0
    readonly property var mealTints: ({ breakfast: Theme.yellow, lunch: Theme.peach, dinner: Theme.mauve, snack: Theme.pink })
    readonly property var mealOrder: ["breakfast", "lunch", "dinner", "snack"]

    component Label: Section {
        color: Theme.overlay1
        Layout.topMargin: 4
    }

    Section {
        title: "TODAY"
        DotText { text: Body.plan; color: Theme.overlay1; glow: 0 }
    }

    // Calories: the number, then the day as a strip that fills meal by meal.
    RowLayout {
        spacing: 12
        DotText {
            text: Math.round(root.kcal.have)
            dot: 4
            gap: 2
            color: root.over ? Theme.red : Theme.peach
        }
        Item { Layout.fillWidth: true }
        DotText {
            Layout.alignment: Qt.AlignBottom
            text: root.over ? Math.round(root.kcal.have - root.kcal.want) + " OVER" : Math.round(root.kcal.want - root.kcal.have) + " LEFT"
            color: root.over ? Theme.red : Theme.subtext0
            glow: 0
        }
    }
    DotGrid {
        cols: 63
        dot: 4
        gap: 2
        cells: {
            // Each column is a slice of the target; past it, red.
            const cols = 63, rows = 4, out = new Array(cols * rows).fill(null);
            const per = Math.max(1, root.kcal.want) / cols;
            let c = 0, carry = 0;
            for (const m of root.mealOrder) {
                carry += Body.meals[m] || 0;
                for (; carry >= per * 0.5 && c < cols; c++, carry -= per)
                    for (let r = 0; r < rows; r++)
                        out[r * cols + c] = String(root.mealTints[m]);
            }
            if (root.over)
                for (let k = cols - Math.min(cols, Math.round((root.kcal.have - root.kcal.want) / per)); k < cols; k++)
                    for (let r = 0; r < rows; r++)
                        out[r * cols + k] = String(Theme.red);
            return out;
        }
    }
    // Which colour is which meal.
    RowLayout {
        spacing: 14
        Repeater {
            model: root.mealOrder
            RowLayout {
                id: meal
                required property string modelData
                spacing: 6
                DotGrid { cols: 1; dot: 4; gap: 2; cells: [String(root.mealTints[meal.modelData])]; Layout.alignment: Qt.AlignVCenter }
                DotText { text: Math.round(Body.meals[meal.modelData] || 0); color: Theme.subtext0; glow: 0 }
            }
        }
    }

    // The rest of the plate, each against its own target.
    Repeater {
        model: [["PROT", "protein", Theme.blue], ["CARB", "carbs", Theme.yellow], ["FAT", "fat", Theme.peach], ["FIBR", "fiber", Theme.green]]
        RowLayout {
            id: macro
            required property var modelData
            readonly property var v: Body.of(modelData[1])
            spacing: 12
            DotText { text: macro.modelData[0]; color: Theme.overlay1; glow: 0; Layout.preferredWidth: 88 }
            DotMeter {
                total: 24
                dot: 5
                gap: 3
                level: macro.v.want > 0 ? macro.v.have / macro.v.want : 0
                color: macro.modelData[2]
            }
            Item { Layout.fillWidth: true }
            DotText { text: Math.round(macro.v.have); color: macro.v.have >= macro.v.want && macro.v.want > 0 ? macro.modelData[2] : Theme.subtext0; glow: 0 }
        }
    }

    Label {
        title: "STEPS"
        divider: true
        DotText { text: Body.steps; color: Theme.teal }
    }
    // The day hour by hour, midnight at the left.
    DotGrid {
        cols: 24
        dot: 8
        gap: 4
        cells: {
            const cols = 24, rows = 6, out = new Array(cols * rows).fill(null);
            const most = Math.max(1, ...Body.hours), now = Theme.demo ? 17 : new Date().getHours();
            for (let c = 0; c < cols; c++) {
                if (Body.hours[c] <= 0)
                    continue;
                const h = Math.max(1, Math.round(rows * Body.hours[c] / most));
                for (let k = 1; k <= h; k++)
                    out[(rows - k) * cols + c] = String(Theme.a(Theme.teal, k === h ? 1 : 0.45));
            }
            // Hours still to come are left out rather than shown empty.
            for (let c = now + 1; c < cols; c++)
                for (let r = 0; r < rows - 1; r++)
                    out[r * cols + c] = "";
            return out;
        }
    }

    Label {
        title: "4 WEEKS"
        divider: true
    }
    // One column a day, today at the right. Calories: green within a tenth
    // of the target, peach over, blue under. Protein and steps: brighter the
    // nearer the goal, full once met.
    Repeater {
        model: ["KCAL", "PROT", "STEP"]
        RowLayout {
            id: line
            required property string modelData
            required property int index
            spacing: 0
            DotText { text: line.modelData; color: Theme.overlay1; glow: 0; Layout.preferredWidth: 96 }
            DotGrid {
                cols: Body.span
                dot: 6
                gap: 4
                cells: Body.days.map(d => {
                    if (line.index === 2)
                        return d.steps > 0 ? String(Theme.a(Theme.teal, Math.min(1, 0.2 + 0.8 * d.steps / Body.stepGoal))) : null;
                    if (!d.logged)
                        return null;
                    if (line.index === 1)
                        return String(Theme.a(Theme.blue, Math.min(1, 0.2 + 0.8 * d.protein / Math.max(1, Body.target.protein || 0))));
                    const ratio = d.kcal / Math.max(1, Body.target.kcal || 0);
                    return String(ratio > 1.1 ? Theme.peach : ratio < 0.9 ? Theme.blue : Theme.green);
                })
            }
        }
    }
}
