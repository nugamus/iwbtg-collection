"""PreToolUse guard for Bash/PowerShell: the client always runs muted, and nothing captures the screen.

Exit 2 blocks the command and shows the reason to the agent. `python -I guard.py --test` self-checks.
"""
import json
import re
import sys

CLIENT = re.compile(r'(iwbtg-client(\.exe)?\b|cargo\s+run\b[^|;&]*-p\s+iwbtg-client\b)')
SCREEN = re.compile(r'CopyFromScreen|screencapture|Get-Screenshot|savescreenshot|nircmd|snippingtool|ImageGrab|pyautogui\.screenshot', re.I)


def reason(cmd):
    for part in re.split(r'[;&|\n]+', cmd):
        if CLIENT.search(part) and '--mute' not in part and 'cargo build' not in part and 'xtask' not in part \
                and 'cargo test' not in part and 'nextest' not in part and 'cargo check' not in part \
                and 'cargo clippy' not in part and 'IWBTG_MUTE=1' not in cmd:
            return 'Start the client with --mute (or IWBTG_MUTE=1): unmuted runs play on the owner\'s speakers.'
    if SCREEN.search(cmd):
        return 'Never capture the screen. Use `cargo xtask test shots` or the BRP screenshot from `cargo xtask live`.'
    return None


def test():
    assert reason('cargo run -p iwbtg-client -- showcase.pkg')
    assert not reason('cargo run -p iwbtg-client -- --mute showcase.pkg')
    assert reason('target/debug/iwbtg-client.exe --select x')
    assert not reason('IWBTG_MUTE=1 target/debug/iwbtg-client --select x')
    assert not reason('cargo build -p iwbtg-client && cargo xtask live')
    assert not reason('cargo nextest run -p iwbtg-client')
    assert reason('Add-Type -A System.Drawing; [Drawing.Graphics]::FromImage($b).CopyFromScreen(0,0,0,0,$s)')
    assert not reason('git status')
    print('ok')


if __name__ == '__main__':
    if sys.argv[1:] == ['--test']:
        test()
        sys.exit(0)
    data = json.load(sys.stdin)
    why = reason((data.get('tool_input') or {}).get('command') or '')
    if why:
        print(why, file=sys.stderr)
        sys.exit(2)
