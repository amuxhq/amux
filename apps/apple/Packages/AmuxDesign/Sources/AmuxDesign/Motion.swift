import Foundation

/// How the app moves.
///
/// A static namespace rather than a field on `Design`, for the same reason
/// `Glass` is one: a skin decides colour, type and how a surface separates
/// itself from the ground, and none of those answers how long a card takes
/// to open. Nothing about a palette implies a duration.
///
/// UIKit animation helpers (`animateStandard`, `animateQuick`) live in
/// `UIKit/AmuxEnvironment.swift` and automatically hold still when
/// `AmuxEnvironment.current.motionDisabled` is true.
public enum Motion {}
