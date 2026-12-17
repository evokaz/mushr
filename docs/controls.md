# Keyboard and mouse

Press F1 to see current bindings. Open F2 → Settings to bind, unbind or reset shortcuts. Select Bind shortcut and enter a key and action separated by a space, such as `alt-m menu`. To move the menu from F2, bind the new key first and then unbind F2. Occupied keys must be unbound before reassignment. Reset restores the default bindings and enables mouse input.

| Default | Action |
|---|---|
| F1, F2, F3 | Help, menu, worlds |
| F4, F5, F6 | Input history, live/history split, next pane |
| F7, F8, F9 | Previous connection, next connection, quick connect |
| F10, F11 | Quit with confirmation, hide the next command |
| Alt+1 through Alt+9 | Switch connections |
| Up, Down | Recall previous or newer commands |
| Left, Right, Home, End | Move within input |
| Ctrl+Left, Ctrl+Right | Move by word |
| Page Up, Page Down, Ctrl+End | Scroll output or return to live output |
| Ctrl+C | Exit immediately |

Key names include `f1` through `f12`, `alt-a` through `alt-z`, `alt-0` through `alt-9` and `ctrl-a` through `ctrl-z`. Ctrl+H, Ctrl+I, Ctrl+J and Ctrl+M share terminal codes with Backspace, Tab and Enter. Some terminals reserve additional shortcuts. Use the names in Help for navigation keys and action names.

Click a connection or pane to focus it, scroll with the mouse wheel, and drag pane dividers to resize. Disable mouse input in Settings to use the terminal’s own selection and scrolling. Changes are saved in `keybindings.json` in the mushr configuration directory.
