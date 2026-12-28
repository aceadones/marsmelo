---
name: Xcode
bundle: com.apple.dt.Xcode
aliases: apple ide, ios development
kind: app
checked: 2026-12-28
---
## Where things are
- File > New > Project..., File > New > File from Template...
- Product > Run (cmd+r), Product > Stop (cmd+.), Product > Build (cmd+b), Product > Test (cmd+u), Product > Clean Build Folder... (shift+cmd+k)
- Run target and device: the menu in the toolbar
## Keys
- shift+cmd+o: Open Quickly
- cmd+0: navigator; opt+cmd+0: inspectors
- cmd+1: files; cmd+5: issues
- shift+cmd+f: find in project
- shift+cmd+y: debug area
- cmd+/: comment
## How to
- Run the app: pick a simulator in the toolbar, cmd+r, wait for Running
- See errors: cmd+5, click one
## Watch out
- A first launch installs components and may ask for a password: the person does it
- Signing errors need the person's Apple team; do not change bundle IDs or certificates
- Builds take minutes; wait, do not press cmd+r again
- "Stop" running app dialog: Replace is fine only for this project
