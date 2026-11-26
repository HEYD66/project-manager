# Creates throwaway demo projects under .\demo for trying scan / git / migration safely.
$ErrorActionPreference = "Stop"
# Outside the IDE workspace on purpose: editors watching the workspace keep folders locked.
$root = Join-Path $env:TEMP "pm-demo"
if (Test-Path $root) { Remove-Item -Recurse -Force $root }
$enc = New-Object System.Text.UTF8Encoding $false
function W($p, $t) { $d = Split-Path $p -Parent; New-Item -ItemType Directory -Force $d | Out-Null; [IO.File]::WriteAllText($p, $t, $enc) }
function G($dir, $remote) {
  git -C $dir init -q -b main
  git -C $dir -c user.email=demo@example.com -c user.name=demo add .
  git -C $dir -c user.email=demo@example.com -c user.name=demo commit -q -m "init"
  if ($remote) { git -C $dir remote add origin $remote }
}
$n1 = -join @([char]0x5546, [char]0x57CE, [char]0x540E, [char]0x53F0)   # shop admin (Chinese name)
$a = Join-Path $root "scattered\$n1"
W "$a\package.json" '{"name":"shop-admin"}'
W "$a\src\index.js" 'console.log(1)'
W "$a\node_modules\lib\package.json" '{}'
W "$a\README.md" '# shop admin'
G $a "https://github.com/acme/shop-admin.git"
W "$a\src\index.js" 'console.log(2)'
W "$a\new-file.txt" 'x'

$b = Join-Path $root "scattered\tmp\data-tool"
W "$b\requirements.txt" 'requests'
W "$b\main.py" 'print(1)'
W "$b\.venv\pyvenv.cfg" 'home = C:\Python'

$c = Join-Path $root "other\rust-cli"
W "$c\Cargo.toml" '[package]'
W "$c\src\main.rs" 'fn main(){}'
G $c "git@github.com:me/rust-cli.git"

$d = Join-Path $root "other\old-site"
W "$d\package.json" '{}'
W "$d\index.html" '<html></html>'

New-Item -ItemType Directory -Force (Join-Path $root "Projects") | Out-Null
"demo created at $root"
