// Shared painting: a set of rounded-square dots, drawn once blurred (the
// bloom) and once crisp. Dots of one colour are filled as a single path.
.pragma library

function paint(ctx, groups, size, glow, passes) {
    var r = size * 0.3;
    function path(cells) {
        ctx.beginPath();
        for (var i = 0; i < cells.length; i++)
            ctx.roundedRect(cells[i][0], cells[i][1], size, size, r, r);
    }
    for (var c in groups) {
        ctx.fillStyle = c;
        if (glow > 0) {
            ctx.shadowColor = c;
            ctx.shadowBlur = glow;
            for (var n = 0; n < passes; n++) {
                path(groups[c]);
                ctx.fill();
            }
        }
        ctx.shadowBlur = 0;
        ctx.shadowColor = "transparent";
        path(groups[c]);
        ctx.fill();
    }
}
