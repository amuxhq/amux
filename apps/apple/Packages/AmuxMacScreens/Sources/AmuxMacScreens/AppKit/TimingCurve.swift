import CoreGraphics

/// A cubic timing curve from (0, 0) to (1, 1) through two control points, as
/// Core Animation's `CAMediaTimingFunction` takes them, for motion the app
/// steps itself frame by frame.
struct TimingCurve {
    let x1: Double, y1: Double, x2: Double, y2: Double

    /// How far along the motion is at `x`, the share of its time gone.
    func callAsFunction(_ x: Double) -> CGFloat {
        guard x > 0 else { return 0 }
        guard x < 1 else { return 1 }
        var t = x
        for _ in 0..<6 {
            let u = 1 - t
            let bx = 3 * u * u * t * x1 + 3 * u * t * t * x2 + t * t * t
            let dbx = 3 * u * u * x1 + 6 * u * t * (x2 - x1) + 3 * t * t * (1 - x2)
            guard abs(dbx) > 1e-6 else { break }
            t = min(max(t - (bx - x) / dbx, 0), 1)
        }
        let u = 1 - t
        return CGFloat(3 * u * u * t * y1 + 3 * u * t * t * y2 + t * t * t)
    }
}
