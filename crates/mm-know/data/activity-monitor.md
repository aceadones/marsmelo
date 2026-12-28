---
name: Activity Monitor
bundle: com.apple.ActivityMonitor
aliases: task manager, processes, cpu usage, memory usage
kind: app
checked: 2026-12-28
---
## Where things are
- Tabs at the top: CPU, Memory, Energy, Disk, Network
- Search field at the top right
- Stop (X in a hexagon) and Info (i) buttons in the toolbar
## Keys
- cmd+1 to 5: CPU, Memory, Energy, Disk, Network
- cmd+f: search
## How to
- What is using the CPU: CPU tab, click the % CPU column until the arrow points down, read the top rows
- What is using memory: Memory tab, sort by Memory; check Memory Pressure at the bottom
- Stop a hung app: select it, the stop button, choose Quit; Force Quit only if Quit fails
## Watch out
- Killing system processes (kernel_task, WindowServer, launchd, loginwindow) logs out or freezes the Mac: never
- Quitting loses unsaved work: ask first
- High use by mds or mdworker is Spotlight indexing and passes
