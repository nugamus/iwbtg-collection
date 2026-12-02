"""PostToolUse: rustfmt every Rust file an Edit or Write touched, so CI's `cargo fmt --check` passes."""
import json
import subprocess
import sys

path = (json.load(sys.stdin).get('tool_input') or {}).get('file_path') or ''
if path.endswith('.rs'):
    subprocess.run(['rustfmt', '--edition', '2024', path], capture_output=True)
