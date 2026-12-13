#!/usr/bin/env python3
"""Exercise trusted Space Debris packages in a disposable home on macOS.

Usage: python3 -B tray/verify-install.py OLD.zip NEW.zip
Both archives must have adjacent .sha256 files. This is an integration test,
not an installer or a safe extractor for untrusted archives.
"""
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile

APP = 'Space Debris.app'
CLI = Path('Contents/Helpers/space-debris')
MENU = Path('Contents/MacOS/SpaceDebrisMenu')
IDENTIFIER = 'local.space-scout.menu'


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def run(args, env=None):
    return subprocess.run([str(x) for x in args], env=env, check=True,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)


def check_checksum(archive):
    sidecar = Path(str(archive) + '.sha256')
    match = re.fullmatch(r'([0-9a-fA-F]{64}) [ *]([^\n\r]+)\s*', sidecar.read_text())
    require(match is not None and match.group(2) == archive.name,
            f'invalid checksum sidecar for {archive.name}')
    digest = hashlib.sha256()
    with archive.open('rb') as source:
        for block in iter(lambda: source.read(1024 * 1024), b''):
            digest.update(block)
    require(digest.hexdigest() == match.group(1).lower(), f'checksum mismatch: {archive.name}')


def version(info, key):
    raw = info.get(key, '')
    require(isinstance(raw, str) and re.fullmatch(r'\d+(?:\.\d+)*', raw),
            f'unsupported {key}: {raw!r}')
    parts = tuple(map(int, raw.split('.')))
    return parts + (0,) * max(0, 4 - len(parts))


def metadata(app):
    with (app / 'Contents/Info.plist').open('rb') as source:
        info = plistlib.load(source)
    require(info.get('CFBundleIdentifier') == IDENTIFIER, 'unexpected bundle identifier')
    require(info.get('CFBundleExecutable') == MENU.name, 'unexpected menu executable')
    require((app / CLI).is_file() and (app / MENU).is_file(), 'missing bundled executables')
    run(['/usr/bin/codesign', '--verify', '--deep', '--strict', app])
    return info


def validate_upgrade(old, new):
    before, after = metadata(old), metadata(new)
    require(version(after, 'CFBundleShortVersionString') > version(before, 'CFBundleShortVersionString'),
            'upgrade version must be newer')
    require(version(after, 'CFBundleVersion') > version(before, 'CFBundleVersion'),
            'upgrade build number must be newer')


def snapshot(paths):
    return {str(path): path.read_bytes() for path in paths}


def assert_preserved(expected):
    for path, contents in expected.items():
        require(Path(path).read_bytes() == contents, f'fixture changed: {path}')


def scan(app, env, home):
    result = run([app / MENU, '--verify-scanner'], env)
    require('space-debris scan' in result.stdout, 'menu did not invoke bundled scanner')
    run([app / CLI, 'scan', 'report'], env)
    report = json.loads((home / 'Library/Application Support/space-scout/latest.json').read_text())
    require(report['mode'] == 'report' and report['items'] == [], 'unexpected scan report')
    return report


def main():
    require(sys.platform == 'darwin', 'this check requires macOS')
    require(len(sys.argv) == 3, __doc__.strip())
    archives = [Path(x).expanduser().resolve(strict=True) for x in sys.argv[1:]]
    for archive in archives:
        check_checksum(archive)
    with tempfile.TemporaryDirectory(prefix='space-debris-upgrade-') as temp:
        root = Path(temp)
        home = root / 'home'
        home.mkdir()
        (home / 'Developer').mkdir()
        (home / 'coding').mkdir()
        env = {'HOME': str(home), 'TMPDIR': temp, 'PATH': '/usr/bin:/bin:/usr/sbin:/sbin', 'LANG': 'C'}
        packages = []
        for name, archive in zip(('old', 'new'), archives):
            dest = root / name
            dest.mkdir()
            run(['/usr/bin/ditto', '-x', '-k', archive, dest])
            packages.append(dest / APP)
        old, new = packages
        validate_upgrade(old, new)
        # Exercise a new installation in a separate home before simulating the upgrade.
        fresh_home = root / 'fresh-home'
        fresh_home.mkdir()
        (fresh_home / 'Developer').mkdir()
        (fresh_home / 'coding').mkdir()
        fresh_env = dict(env, HOME=str(fresh_home))
        fresh_app = fresh_home / 'Applications' / APP
        fresh_app.parent.mkdir()
        shutil.copytree(new, fresh_app, symlinks=True)
        metadata(fresh_app)
        scan(fresh_app, fresh_env, fresh_home)
        # A downgrade and equal version must fail validation before any replacement.
        for first, second in ((new, old), (old, old)):
            try:
                validate_upgrade(first, second)
            except RuntimeError as error:
                require(str(error) == 'upgrade version must be newer', str(error))
            else:
                raise RuntimeError('invalid upgrade unexpectedly accepted')
        app = home / 'Applications' / APP
        app.parent.mkdir()
        shutil.copytree(old, app, symlinks=True)
        metadata(app)
        first_report = scan(app, env, home)
        support = home / 'Library/Application Support/space-scout'
        config = home / '.config/space-scout/config.toml'
        config.parent.mkdir(parents=True)
        config.write_text('# preserved config fixture\n')
        roots = config.parent / 'roots.txt'
        roots.write_text('Developer\ncoding\n')
        feedback = support / 'eval-cases.json'
        feedback.write_text('[]\n')
        history = support / 'report-fixture.json'
        history.write_text(json.dumps(first_report) + '\n')
        local = home / '.local/bin/space-debris'
        local.parent.mkdir(parents=True)
        marker = home / 'local-cli-ran'
        local.write_text(f'#!/bin/sh\ntouch "{marker}"\nexit 99\n')
        local.chmod(0o755)
        agent = home / 'Library/LaunchAgents/local.space-scout.plist'
        agent.parent.mkdir(parents=True)
        # A source install schedules the executable it was started from; keep that
        # stale path as data only and never invoke launchctl or the fixture.
        agent.write_bytes(plistlib.dumps({'Label': 'local.space-scout',
            'ProgramArguments': [str(local), 'run', 'report'], 'RunAtLoad': True,
            'StartInterval': 1800, 'ProcessType': 'Background'}))
        preserved = snapshot([config, roots, feedback, history, agent, local,
                              support / 'latest.json'])
        rollback = root / 'rollback.app'
        app.rename(rollback)
        shutil.copytree(new, app, symlinks=True)
        metadata(app)
        assert_preserved(preserved)
        second_report = scan(app, env, home)
        require(second_report['id'] != first_report['id'], 'scan did not create a fresh report')
        require(not marker.exists(), 'bundled scanner unexpectedly used local CLI')
        preserved_after_scan = snapshot([config, roots, feedback, history, agent, local,
                                         support / 'latest.json'])
        shutil.rmtree(app)
        rollback.rename(app)
        metadata(app)
        assert_preserved(preserved_after_scan)
        scan(app, env, home)
        require(not marker.exists(), 'rollback unexpectedly used local CLI')
        preserved_after_rollback = snapshot([config, roots, feedback, history, agent, local,
                                             support / 'latest.json'])
        shutil.rmtree(app)
        require(not app.exists(), 'app removal failed')
        assert_preserved(preserved_after_rollback)
        old_info, new_info = metadata(old), metadata(new)
        print(f"PASS: {old.name} {old_info['CFBundleShortVersionString']} "
              f"(build {old_info['CFBundleVersion']}) -> "
              f"{new_info['CFBundleShortVersionString']} (build {new_info['CFBundleVersion']}); "
              'fresh installation and scans, fixtures, '
              'downgrade rejection, rollback and removal verified in temporary home')
        print('Schedule plist preserved as inert data; no launchctl or live installation was exercised.')


if __name__ == '__main__':
    try:
        main()
    except (OSError, ValueError, RuntimeError, KeyError, subprocess.CalledProcessError) as error:
        if isinstance(error, subprocess.CalledProcessError) and error.stderr:
            print(error.stderr.strip(), file=sys.stderr)
        print(f'FAIL: {error}', file=sys.stderr)
        sys.exit(1)
