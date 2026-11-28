# Transfigure demo: `vhs docs/tapes/demo.tape` from the repo root (needs a release build).
Output docs/assets/demo.gif
Set Shell "bash"
Set FontSize 18
Set Width 1280
Set Height 720
Set Padding 24
Set WindowBar Colorful
Set Theme {"name": "Transfigure", "black": "#14161B", "red": "#F87171", "green": "#10B981", "yellow": "#FBBF24", "blue": "#60A5FA", "magenta": "#F97316", "cyan": "#2DD4BF", "white": "#F3F4F6", "brightBlack": "#9CA3AF", "brightRed": "#FCA5A5", "brightGreen": "#34D399", "brightYellow": "#FCD34D", "brightBlue": "#93C5FD", "brightMagenta": "#FB923C", "brightCyan": "#5EEAD4", "brightWhite": "#FFFFFF", "background": "#0D0E11", "foreground": "#F3F4F6", "selection": "#2A2D35", "cursor": "#F97316"}
Set TypingSpeed 40ms
Hide
Type `export PS1='\[\e[38;2;249;115;22m\]❯\[\e[0m\] ' TFG_CONFIG_DIR=$(mktemp -d) TFG_TOOLS_PATH=/nonexistent COLORTERM=truecolor PATH="$PWD/target/release:$PATH"; D=$(mktemp -d); cp -R Checkpoints/M3/samples/photo.png Checkpoints/M3/samples/data.json Checkpoints/M3/samples/site "$D"; cd "$D"; echo '{"app":"Transfigure","tags":["convert","compress"],"stars":42}' > data.json; tfg config >/dev/null 2>&1; clear` Enter
Sleep 1s
Show
Type "tfg photo.png photo.webp"
Sleep 400ms Enter Sleep 2s
Type "tfg data.json data.yaml && head -4 data.yaml"
Sleep 400ms Enter Sleep 2.2s
Type "tfg compress site --as tar.zst"
Sleep 400ms Enter Sleep 2s
Type "tfg route site.tar.zst site.zip"
Sleep 400ms Enter Sleep 3s
Type "clear; tfg"
Sleep 300ms Enter Sleep 2.5s
Type "@pho"
Sleep 1.2s Enter Sleep 1.8s
Type "avif"
Sleep 1.2s Enter Sleep 3s
Escape Sleep 1s
Type "data.json toml"
Sleep 600ms Enter Sleep 2.5s
Ctrl+C Sleep 1s
