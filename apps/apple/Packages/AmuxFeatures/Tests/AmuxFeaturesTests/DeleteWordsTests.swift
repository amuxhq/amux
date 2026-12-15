import AmuxCore
import AmuxWords
import Foundation
import XCTest

/// What a delete's confirmation says for every worktree warning state.
final class DeleteWordsTests: XCTestCase {
    private let dirty = WorkspaceGoes(
        uncommitted: ChangeTotals(files: 3, added: 42, removed: 7),
        branch: "fix-scroll",
        branchCommits: nil)
    private let clean = WorkspaceGoes(uncommitted: nil, branch: "fix-scroll", branchCommits: nil)

    func testUncommittedChangesAndTheBranchAreBothNamed() {
        XCTAssertEqual(
            DeleteWords.workspace(dirty), "Its worktree is removed too, with 3 uncommitted files (+42 \u{2212}7).")
        XCTAssertEqual(
            DeleteWords.lines(for: .goes(dirty))?.workspace,
            "Its worktree is removed too, with 3 uncommitted files (+42 \u{2212}7).")
        XCTAssertEqual(DeleteWords.lines(for: .goes(dirty))?.settled, true)
        XCTAssertEqual(DeleteWords.branch(dirty), "The branch fix-scroll stays if anything was committed to it.")
        XCTAssertEqual(
            DeleteWords.message(descendants: 0, warning: .goes(dirty)),
            "Its chat is deleted on every device. Its worktree is removed too, with 3 uncommitted files "
                + "(+42 \u{2212}7). The branch fix-scroll stays if anything was committed to it.")
        XCTAssertEqual(
            DeleteWords.message(descendants: 2, warning: .goes(dirty)),
            "Its chat is deleted on every device, with its subagents. Its worktree is removed too, with 3 "
                + "uncommitted files (+42 \u{2212}7). The branch fix-scroll stays if anything was committed to it.")
    }

    func testTheBranchLineSaysWhatTheHostCounted() {
        let counted = { (commits: UInt32?) in
            WorkspaceGoes(uncommitted: nil, branch: "fix-scroll", branchCommits: commits)
        }
        XCTAssertEqual(
            DeleteWords.branch(counted(0)), "The branch fix-scroll goes too, since nothing was committed to it.")
        XCTAssertEqual(DeleteWords.branch(counted(1)), "The branch fix-scroll keeps its 1 commit.")
        XCTAssertEqual(DeleteWords.branch(counted(3)), "The branch fix-scroll keeps its 3 commits.")
        XCTAssertEqual(
            DeleteWords.branch(counted(nil)), "The branch fix-scroll stays if anything was committed to it.")
        XCTAssertEqual(
            DeleteWords.message(descendants: 0, warning: .goes(counted(2))),
            "Its chat is deleted on every device. Its worktree is removed too. "
                + "The branch fix-scroll keeps its 2 commits.")
    }

    func testOneUncommittedFileIsSingular() {
        let one = WorkspaceGoes(uncommitted: ChangeTotals(files: 1, added: 0, removed: 4), branch: nil, branchCommits: nil)
        XCTAssertEqual(DeleteWords.workspace(one), "Its worktree is removed too, with 1 uncommitted file (\u{2212}4).")
        let uncounted = WorkspaceGoes(uncommitted: ChangeTotals(files: 2, added: 0, removed: 0), branch: nil, branchCommits: nil)
        XCTAssertEqual(DeleteWords.workspace(uncounted), "Its worktree is removed too, with 2 uncommitted files.")
    }

    func testACleanWorktreeOnlySaysItGoes() {
        XCTAssertEqual(DeleteWords.workspace(clean), "Its worktree is removed too.")
        XCTAssertEqual(
            DeleteWords.message(descendants: 0, warning: .goes(clean)),
            "Its chat is deleted on every device. Its worktree is removed too. "
                + "The branch fix-scroll stays if anything was committed to it.")
    }

    func testADetachedHeadNamesNoBranch() {
        let unbranched = WorkspaceGoes(uncommitted: ChangeTotals(files: 3, added: 42, removed: 7), branch: nil, branchCommits: nil)
        XCTAssertNil(DeleteWords.branch(unbranched))
        XCTAssertEqual(
            DeleteWords.message(descendants: 0, warning: .goes(unbranched)),
            "Its chat is deleted on every device. Its worktree is removed too, with 3 uncommitted files "
                + "(+42 \u{2212}7).")
    }

    func testAWorkspaceThatStaysKeepsTodaysWords() {
        XCTAssertEqual(
            DeleteWords.message(descendants: 0, warning: nil),
            "Its chat is deleted on every device. Its edits stay.")
        XCTAssertEqual(
            DeleteWords.message(descendants: 1, warning: nil),
            "Its chat is deleted on every device, with its subagents. Its edits stay.")
        XCTAssertNil(DeleteWords.lines(for: nil))
    }

    func testCheckingAndUnknownStates() {
        XCTAssertEqual(
            DeleteWords.lines(for: .checking)?.workspace,
            "Checking whether its worktree is removed too\u{2026}")
        XCTAssertEqual(DeleteWords.lines(for: .checking)?.settled, false)
        XCTAssertNil(DeleteWords.lines(for: .checking)?.branch)

        let unknown = "Its worktree couldn\u{2019}t be checked. If it\u{2019}s removed too, it stays on disk while it "
            + "has uncommitted changes."
        XCTAssertEqual(DeleteWords.lines(for: .unknown)?.workspace, unknown)
        XCTAssertEqual(DeleteWords.lines(for: .unknown)?.settled, false)
        XCTAssertNil(DeleteWords.lines(for: .unknown)?.branch)

        XCTAssertTrue(DeleteWords.discards(.goes(dirty)))
        XCTAssertFalse(DeleteWords.discards(.goes(clean)))
        XCTAssertFalse(DeleteWords.discards(.checking))
        XCTAssertFalse(DeleteWords.discards(.unknown))
        XCTAssertFalse(DeleteWords.discards(nil))
    }
}
