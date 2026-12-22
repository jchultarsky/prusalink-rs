; heat-test.gcode: warms the nozzle to 50 C and the bed to 40 C, then cools down.
;
; For the Original Prusa MINI and MINI+. Clear the bed first: the printer homes, then
; the head waits 50 mm above the bed. Too cool to melt filament, and none is used.
; About 2 minutes plus warming up. Use it to watch temperatures change.

M73 P0 R3
M862.3 P "MINI" ; stop here on any other printer model
G21 ; millimeters
G90 ; absolute coordinates
M83 ; relative extruder moves (this file has none)
G28 ; home all axes
G1 Z50 F720
M140 S40 ; start warming the bed
M104 S50 ; start warming the nozzle
M190 S40 ; wait for the bed
M109 S50 ; wait for the nozzle

; Hold for 2 minutes, in short waits so that pause and stop react quickly.
M73 P10 R2
G4 S5
M73 P14 R2
G4 S5
M73 P18 R2
G4 S5
M73 P21 R2
G4 S5
M73 P25 R2
G4 S5
M73 P29 R2
G4 S5
M73 P32 R2
G4 S5
M73 P36 R2
G4 S5
M73 P40 R2
G4 S5
M73 P44 R2
G4 S5
M73 P48 R2
G4 S5
M73 P51 R2
G4 S5
M73 P55 R1
G4 S5
M73 P59 R1
G4 S5
M73 P62 R1
G4 S5
M73 P66 R1
G4 S5
M73 P70 R1
G4 S5
M73 P74 R1
G4 S5
M73 P78 R1
G4 S5
M73 P81 R1
G4 S5
M73 P85 R1
G4 S5
M73 P89 R1
G4 S5
M73 P92 R1
G4 S5
M73 P96 R1
G4 S5

M104 S0 ; nozzle heater off
M140 S0 ; bed heater off
M107 ; fan off
M84 ; motors off
M73 P100 R0
