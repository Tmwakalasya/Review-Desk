"""Build the native CLI and stage Tauri's target-suffixed external binary."""
import pathlib
import shutil
import subprocess

root = pathlib.Path(__file__).resolve().parent.parent
host = next(line.split(': ', 1)[1] for line in subprocess.check_output(
    ['rustc', '-vV'], text=True).splitlines() if line.startswith('host: '))
suffix = '.exe' if 'windows' in host else ''
subprocess.run(['cargo', 'build', '--locked', '--release', '--bin', 'review-desk',
                '--target', host], cwd=root, check=True)
destination = root / 'src-tauri' / 'binaries'
destination.mkdir(exist_ok=True)
shutil.copy2(root / 'target' / host / 'release' / ('review-desk' + suffix),
             destination / ('review-desk-' + host + suffix))
