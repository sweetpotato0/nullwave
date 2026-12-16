import Foundation

/// Topologically ordered commits, newest first. Track targets are parent hashes,
/// so unrelated heads stay separate and shared ancestors join the same lane.
struct GitGraphLayout {
    struct Edge {
        let from: Int
        let to: Int
        let color: Int
    }
    struct Row {
        let lane: Int
        let color: Int
        let incoming: [Edge]
        let outgoing: [Edge]
        let width: Int
    }
    let rows: [Row]

    init(commits: [(hash: String, parents: [String])]) {
        var tracks: [(hash: String, color: Int)] = []
        var nextColor = 0
        var result: [Row] = []
        for commit in commits {
            let before = tracks
            let lane: Int
            if let existing = tracks.firstIndex(where: { $0.hash == commit.hash }) {
                lane = existing
            } else {
                lane = tracks.count
                tracks.append((commit.hash, nextColor))
                nextColor += 1
            }
            let color = tracks[lane].color
            let incoming = before.indices.map { Edge(from: $0, to: $0, color: before[$0].color) }
            tracks.remove(at: lane)
            for (index, parent) in commit.parents.enumerated() where !tracks.contains(where: { $0.hash == parent }) {
                if index == 0 { tracks.insert((parent, color), at: min(lane, tracks.count)) }
                else { tracks.append((parent, nextColor)); nextColor += 1 }
            }
            var outgoing: [Edge] = []
            for index in before.indices where index != lane {
                if let destination = tracks.firstIndex(where: { $0.hash == before[index].hash }) {
                    outgoing.append(Edge(from: index, to: destination, color: before[index].color))
                }
            }
            for parent in commit.parents {
                if let destination = tracks.firstIndex(where: { $0.hash == parent }) {
                    outgoing.append(Edge(from: lane, to: destination, color: tracks[destination].color))
                }
            }
            result.append(Row(lane: lane, color: color, incoming: incoming, outgoing: outgoing,
                              width: max(lane + 1, before.count, tracks.count)))
        }
        rows = result
    }
}
