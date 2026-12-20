#!/bin/sh
# Refuses what the Apple apps' sources must not contain.
#
# Both apps are native: the iPhone app is UIKit, the Mac app AppKit. They
# share a model (the Rust core's mirrors) and each draws it in its own
# platform's views. So, across apps/apple:
#
#   * No SwiftUI, and none of the bridges into it. A SwiftUI view inside a
#     UIKit or AppKit screen brings its own layout pass, its own idea of when
#     to redraw and a second accessibility tree, and the seams between the two
#     were where the apps' layout, input and lifetime bugs lived.
#
# And in the iPhone screens (AmuxFeatures):
#
#   * A spinner. Nothing these screens wait for is worth covering readable
#     content with a symbol that says only "wait": a wait under 300 ms is over
#     before a spinner would have been noticed, and a longer one has something
#     true to show meanwhile — the remembered fleet, visibly marked as
#     unconfirmed until its host answers. If a screen ever earns one, it earns a
#     delayed wrapper with a measured threshold, and this rule changes with it.
#   * A table view. Lists are collection views, whose list configuration
#     carries the system's swipe actions and context menus; one list kind keeps
#     every list's rows, separators and selection alike.
#
# It checks itself first: the rules are run against files written to be wrong,
# so a lint that has stopped being able to fail says so instead of passing.

set -eu

apple=${AMUX_APPLE_SOURCES:-apps/apple}
screens=${AMUX_FEATURES_SOURCES:-$apple/Packages/AmuxFeatures/Sources/AmuxFeatures}

swiftui='^[[:space:]]*(@[A-Za-z_]+[[:space:]]+)?((public|package|internal|fileprivate|private)[[:space:]]+)?import[[:space:]]+((struct|class|enum|protocol|typealias|func|var|let)[[:space:]]+)?SwiftUI(Core)?\b|\b(UIHosting[A-Za-z]*|NSHosting[A-Za-z]*|UIViewRepresentable|UIViewControllerRepresentable|UIGestureRecognizerRepresentable|NSViewRepresentable|NSViewControllerRepresentable)\b'

# Every complaint about the sources under `apple`, with `screens` as the
# iPhone screens among them, one per line. Says nothing and answers 0 when
# they are clean.
scan() {
    scan_apple=$1
    scan_screens=$2
    complaints=0

    for file in $(find "$scan_apple" -name '*.swift' | sort); do
        found=$(grep -nE "$swiftui" "$file" || true)
        if [ -n "$found" ]; then
            echo "$file: reaches for SwiftUI; the apps draw in UIKit and AppKit only"
            echo "$found" | sed 's/^/    /'
            complaints=$((complaints + 1))
        fi
    done

    for file in $(find "$scan_screens" -name '*.swift' | sort); do
        spinner=$(grep -nE '\bUIActivityIndicatorView\b' "$file" || true)
        if [ -n "$spinner" ]; then
            echo "$file: draws a spinner; a wait under 300 ms needs none and a longer one shows what it already knows"
            echo "$spinner" | sed 's/^/    /'
            complaints=$((complaints + 1))
        fi
        table=$(grep -nE '\bUITableView[A-Za-z]*\b' "$file" || true)
        if [ -n "$table" ]; then
            echo "$file: uses a table view; a list is a collection view with a list configuration"
            echo "$table" | sed 's/^/    /'
            complaints=$((complaints + 1))
        fi
    done

    [ "$complaints" -eq 0 ]
}

# Runs the rules against sources written to break each of them, so a rule that
# has stopped catching anything is caught here rather than in review.
self_test() {
    fixtures=$(mktemp -d)
    trap 'rm -rf "$fixtures"' EXIT
    mkdir -p "$fixtures/Mac" "$fixtures/Screens"

    printf 'import SwiftUI\n' > "$fixtures/Mac/Importing.swift"
    printf 'public import SwiftUI\n' > "$fixtures/Mac/Public.swift"
    printf 'import struct SwiftUI.Color\n' > "$fixtures/Mac/OneType.swift"
    printf 'import SwiftUICore\n' > "$fixtures/Mac/Core.swift"
    printf 'import AppKit\nlet host = NSHostingView(rootView: EmptyView())\n' > "$fixtures/Mac/Hosting.swift"
    printf 'import UIKit\nstruct Bridge: UIViewRepresentable {}\n' > "$fixtures/Screens/Bridge.swift"
    printf 'import UIKit\nlet waiting = UIActivityIndicatorView()\n' > "$fixtures/Screens/Waiting.swift"
    printf 'import UIKit\nfinal class Rows: UITableViewController {}\n' > "$fixtures/Screens/Rows.swift"

    found=$(scan "$fixtures" "$fixtures/Screens" || true)
    for expected in Importing.swift Public.swift OneType.swift Core.swift Hosting.swift Bridge.swift Waiting.swift Rows.swift; do
        case $found in
            *"$expected"*) ;;
            *)
                echo "feature-lint cannot catch $expected any more; the rule it breaks is not working"
                exit 1
                ;;
        esac
    done

    rm "$fixtures"/Mac/*.swift "$fixtures"/Screens/*.swift
    printf 'import AppKit\n// Drawn without SwiftUI.\nfinal class Fine: NSView {}\n' > "$fixtures/Mac/Fine.swift"
    printf 'import UIKit\nfinal class Fine: UICollectionViewCell {}\n' > "$fixtures/Screens/Fine.swift"
    if ! scan "$fixtures" "$fixtures/Screens" > /dev/null; then
        echo "feature-lint complains about sources that break none of its rules"
        exit 1
    fi

    rm -rf "$fixtures"
    trap - EXIT
}

self_test

if [ ! -d "$screens" ]; then
    echo "no sources at $screens; run this from the checkout root" >&2
    exit 1
fi

if scan "$apple" "$screens"; then
    echo "$apple: no SwiftUI; $screens: no spinners, no table views"
else
    exit 1
fi
