# Benchmark: `vhs docs/tapes/bench.tape` from the repo root on macOS (needs a release build).
# Compares tfg with the tools that ship with macOS, on the same files.
Output docs/assets/bench.gif
Set Shell "bash"
Set FontSize 18
Set Width 1280
Set Height 720
Set Padding 24
Set WindowBar Colorful
Set Theme {"name": "Transfigure", "black": "#14161B", "red": "#F87171", "green": "#10B981", "yellow": "#FBBF24", "blue": "#60A5FA", "magenta": "#F97316", "cyan": "#2DD4BF", "white": "#F3F4F6", "brightBlack": "#9CA3AF", "brightRed": "#FCA5A5", "brightGreen": "#34D399", "brightYellow": "#FCD34D", "brightBlue": "#93C5FD", "brightMagenta": "#FB923C", "brightCyan": "#5EEAD4", "brightWhite": "#FFFFFF", "background": "#0D0E11", "foreground": "#F3F4F6", "selection": "#2A2D35", "cursor": "#F97316"}
Set TypingSpeed 40ms
Hide
Type `export PS1='\[\e[38;2;249;115;22m\]❯\[\e[0m\] ' TIMEFORMAT=$'\e[38;2;16;185;129m  took %Rs\e[0m' TFG_CONFIG_DIR=$(mktemp -d) TFG_TOOLS_PATH=/nonexistent PATH="$PWD/target/release:$PATH"; R="$PWD"; D=$(mktemp -d); cd "$D"; mkdir photos; for i in $(seq -w 1 40); do cp "$R/Checkpoints/M3/samples/photo.png" photos/p$i.png; done; mkdir code; cp -R "$R/Reference/." code/; tfg config >/dev/null 2>&1; clear` Enter
Sleep 2s
Show
Type "# 40 photos to JPEG: macOS sips vs tfg"
Enter Sleep 300ms
Type `time for f in photos/*.png; do sips -s format jpeg "$f" --out "${f%.png}.jpg" >/dev/null; done`
Enter
Wait@180s /❯\s*$/
Sleep 1.5s
Type "rm photos/*.jpg; time tfg photos/*.png --to jpeg -q"
Enter
Wait@180s /❯\s*$/
Sleep 1.5s
Type "# a project folder to tar.gz: tar vs tfg"
Enter Sleep 300ms
Type "du -sh code"
Enter
Wait@180s /❯\s*$/
Sleep 1.5s
Type "time tar -czf a.tar.gz code"
Enter
Wait@180s /❯\s*$/
Sleep 1.5s
Type "time tfg compress code --as tar.gz -q"
Enter
Wait@180s /❯\s*$/
Sleep 1.5s
Type "ls -lh a.tar.gz code.tar.gz | awk '{print $5, $9}'"
Enter
Wait@180s /❯\s*$/
Sleep 1.5s
