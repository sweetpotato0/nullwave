import Foundation

@main struct GitGraphLayoutTests {
    static func main() {
        let linear = GitGraphLayout(commits: [("a", ["b"]), ("b", ["c"]), ("c", [])]).rows
        precondition(linear.allSatisfy { $0.lane == 0 })
        precondition(linear[0].incoming.isEmpty && linear[2].outgoing.isEmpty)
        precondition(linear[0].outgoing[0].to == linear[1].incoming[0].from)
        let merge = GitGraphLayout(commits: [("merge", ["a", "b"]), ("a", ["base"]), ("b", ["base"]), ("base", [])]).rows
        precondition(merge[0].outgoing.count == 2)
        precondition(merge[1].lane == 0 && merge[2].lane == 1)
        precondition(merge[2].outgoing.contains { $0.from == 1 && $0.to == 0 })
        precondition(merge[3].lane == 0 && merge[3].outgoing.isEmpty)
        for index in 0..<(merge.count - 1) {
            let below = Set(merge[index].outgoing.map(\.to))
            let above = Set(merge[index + 1].incoming.map(\.from))
            precondition(below == above, "Tracks must meet at every row boundary")
        }
        let heads = GitGraphLayout(commits: [("x", ["root"]), ("y", ["root"]), ("root", [])]).rows
        precondition(heads[1].lane == 1)
        precondition(heads[1].outgoing.contains { $0.from == 1 && $0.to == 0 })
        print("Git graph layout tests passed")
    }
}
