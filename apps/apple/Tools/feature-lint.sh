#!/bin/sh
# Refuses what the iPhone app's sources must not contain.
#
# The app draws the Rust core's mirrors in UIKit. So, across apps/apple:
#
#   * No SwiftUI, and none of the bridges into it. A SwiftUI view inside a
#     UIKit screen brings its own layout pass, its own idea of when to redraw
#     and a second accessibility tree, and the seams between the two were
#     where the app's layout, input and lifetime bugs lived.
#
# It checks itself first: the rule is run against files written to be wrong,
# so a lint that has stopped being able to fail says so instead of passing.

set -eu

apple=${AMUX_APPLE_SOURCES:-apps/apple}

swiftui='^[[:space:]]*(@[A-Za-z_]+[[:space:]]+)?((public|package|internal|fileprivate|private)[[:space:]]+)?import[[:space:]]+((struct|class|enum|protocol|typealias|func|var|let)[[:space:]]+)?SwiftUI(Core)?\b|\b(UIHosting[A-Za-z]*|UIViewRepresentable|UIViewControllerRepresentable|UIGestureRecognizerRepresentable)\b'

# Every complaint about the sources under `apple`, one per line. Says nothing
# and answers 0 when they are clean.
scan() {
    complaints=0

    for file in $(find "$1" -name '*.swift' | sort); do
        found=$(grep -nE "$swiftui" "$file" || true)
        if [ -n "$found" ]; then
            echo "$file: reaches for SwiftUI; the app draws in UIKit only"
            echo "$found" | sed 's/^/    /'
            complaints=$((complaints + 1))
        fi
    done

    [ "$complaints" -eq 0 ]
}

# Runs the rule against sources written to break it, so one that has stopped
# catching anything is caught here rather than in review.
self_test() {
    fixtures=$(mktemp -d)
    trap 'rm -rf "$fixtures"' EXIT

    printf 'import SwiftUI\n' > "$fixtures/Importing.swift"
    printf 'public import SwiftUI\n' > "$fixtures/Public.swift"
    printf 'import struct SwiftUI.Color\n' > "$fixtures/OneType.swift"
    printf 'import SwiftUICore\n' > "$fixtures/Core.swift"
    printf 'import UIKit\nlet host = UIHostingController(rootView: EmptyView())\n' > "$fixtures/Hosting.swift"
    printf 'import UIKit\nstruct Bridge: UIViewRepresentable {}\n' > "$fixtures/Bridge.swift"

    found=$(scan "$fixtures" || true)
    for expected in Importing.swift Public.swift OneType.swift Core.swift Hosting.swift Bridge.swift; do
        case $found in
            *"$expected"*) ;;
            *)
                echo "feature-lint cannot catch $expected any more; the rule it breaks is not working"
                exit 1
                ;;
        esac
    done

    rm "$fixtures"/*.swift
    printf 'import UIKit\n// Drawn without SwiftUI.\nfinal class Fine: UIView {}\n' > "$fixtures/Fine.swift"
    if ! scan "$fixtures" > /dev/null; then
        echo "feature-lint complains about sources that do not break its rule"
        exit 1
    fi

    rm -rf "$fixtures"
    trap - EXIT
}

self_test

if [ ! -d "$apple" ]; then
    echo "no sources at $apple; run this from the checkout root" >&2
    exit 1
fi

if scan "$apple"; then
    echo "$apple: no SwiftUI"
else
    exit 1
fi
