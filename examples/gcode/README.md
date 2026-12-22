# Sample G-code files

Small files for trying uploads, prints and job control on a real printer.

They are for the **Original Prusa MINI and MINI+** only. Each file checks the printer model
first, but don't rely on that to run them on another printer.

| File | What it does | Heats | Filament | Time |
|---|---|---|---|---|
| [`motion-test.gcode`](motion-test.gcode) | Homes, then moves the head in squares 30 to 50 mm above the bed | No | None | About 4 min |
| [`heat-test.gcode`](heat-test.gcode) | Homes, then warms up, waits and cools down | Nozzle 50 °C, bed 40 °C | None | About 2 min, plus warming up |
| [`small-print.gcode`](small-print.gcode) | Prints a 25 × 25 × 2 mm tile | Nozzle 215 °C, bed 60 °C | 1.6 g of PLA | About 7 min, plus heating and leveling |

Start with `motion-test.gcode`.

`motion-test.gcode` has run to the end on a real MINI+. `heat-test.gcode` and
`small-print.gcode` have only been tried with the mock printer, so watch them closely.

> [!WARNING]
> These files move and heat a real machine. Clear the bed and stay near the printer.
> `small-print.gcode` needs a 0.4 mm nozzle and PLA loaded.

## Use

With the [`prusalink` command](../../cli/README.md), from the root of this repository:

```sh
prusalink upload examples/gcode/motion-test.gcode
prusalink print motion-test.gcode
prusalink monitor
```

While it runs, try these from a second terminal:

```sh
prusalink pause
prusalink resume
prusalink stop
```

Delete the file from the printer when it is idle again:

```sh
prusalink delete motion-test.gcode
```

Or use the `upload` example, which can also start the print:

```sh
cargo run --example upload -- examples/gcode/motion-test.gcode --print
```

## Where they come from

`motion-test.gcode` and `heat-test.gcode` are written for this repository.
`small-print.gcode` was sliced with PrusaSlicer 2.7.2 and its stock MINI, PLA and 0.20 mm
QUALITY profiles.

To print on another model, slice your own file with that printer's profile.
