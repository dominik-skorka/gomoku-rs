// Plays a move on the server at the first argument and reads an error.

import Foundation
import GomokuClient

GomokuClientAPIConfiguration.shared.basePath = CommandLine.arguments[1]

func request(_ brain: String) -> MoveRequest {
    MoveRequest(
        board: Board(size: 9), brain: brain, brainOverrides: ["depth": 2], sideToMove: ._1)
}

let reply = try await MovesAPI.chooseMove(moveRequest: request("alphabeta"))
print("moved to \(reply.move.position), depth \(String(describing: reply.settings["depth"]))")
precondition((0..<9).contains(reply.move.row) && (0..<9).contains(reply.move.col))
precondition(reply.settings["depth"]?.intValue == 2)

do {
    _ = try await MovesAPI.chooseMove(moveRequest: request("nobody"))
    fatalError("an unknown brain moved")
} catch ErrorResponse.error(let status, let data, _, _) {
    let problem = try JSONDecoder().decode(Problem.self, from: data ?? Data())
    print("refused with \(problem.status) \(problem.code): \(problem.detail)")
    precondition(status == 404 && problem.status == 404 && problem.code == "unknown_brain")
    precondition(problem.available?.contains("alphabeta") == true)
}
