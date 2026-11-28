# Transfigure demo: `vhs docs/tapes/demo.tape` from the repo root (needs a release build).
Output docs/assets/demo.gif
Set Shell "bash"
Set FontSize 18
Set Width 1280
Set Height 720
Set Padding 24
Set WindowBar Colorful
Set Theme {"name": "Transfigure", "black": "#15151C", "red": "#F87171", "green": "#4ADE80", "yellow": "#FACC15", "blue": "#38BDF8", "magenta": "#8B7CFF", "cyan": "#38BDF8", "white": "#E6E6EB", "brightBlack": "#8A8A96", "brightRed": "#F87171", "brightGreen": "#4ADE80", "brightYellow": "#FACC15", "brightBlue": "#38BDF8", "brightMagenta": "#A99BFF", "brightCyan": "#7DD3FC", "brightWhite": "#FFFFFF", "background": "#0B0B0F", "foreground": "#E6E6EB", "selection": "#24203F", "cursor": "#8B7CFF"}
Set TypingSpeed 40ms
Hide
Type `export PS1='\[\e[38;2;139;124;255m\]❯\[\e[0m\] ' TFG_CONFIG_DIR=$(mktemp -d) TFG_TOOLS_PATH=/nonexistent COLORTERM=truecolor PATH="$PWD/target/release:$PATH"; D=$(mktemp -d); cp -R Checkpoints/M3/samples/photo.png Checkpoints/M3/samples/data.json Checkpoints/M3/samples/site "$D"; cd "$D"; echo '{"app":"Transfigure","tags":["convert","compress"],"stars":42}' > data.json; tfg config >/dev/null 2>&1; clear` Enter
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
