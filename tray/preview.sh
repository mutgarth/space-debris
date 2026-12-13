#!/bin/bash
set -eu
cd "$(dirname "$0")/.."
mkdir -p target
sed '/^app.run()/d' tray/main.swift > target/preview.swift
cat tray/preview.swift >> target/preview.swift
swiftc -swift-version 5 target/preview.swift -o target/preview
target/preview "$@"
