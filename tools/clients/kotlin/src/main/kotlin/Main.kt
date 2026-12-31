import org.openapitools.client.apis.MovesApi
import org.openapitools.client.infrastructure.ClientError
import org.openapitools.client.infrastructure.ClientException
import org.openapitools.client.infrastructure.Serializer
import org.openapitools.client.models.Board
import org.openapitools.client.models.MoveRequest
import org.openapitools.client.models.Problem
import org.openapitools.client.models.Stone

/** Plays a move on the server at the first argument and reads an error. */
fun main(args: Array<String>) {
    val moves = MovesApi(args[0])
    val request = MoveRequest(
        board = Board(size = 9),
        brain = "alphabeta",
        sideToMove = Stone._1,
        brainOverrides = mapOf("depth" to 2),
    )
    val reply = moves.chooseMove(request)
    println("moved to ${reply.move.position}, depth ${reply.settings["depth"]}")
    check(reply.move.row in 0..8 && reply.move.col in 0..8)
    check((reply.settings["depth"] as Number).toInt() == 2)

    try {
        moves.chooseMove(request.copy(brain = "nobody"))
        error("an unknown brain moved")
    } catch (failure: ClientException) {
        val body = (failure.response as ClientError<*>).body as String
        val problem = Serializer.moshi.adapter(Problem::class.java).fromJson(body)!!
        println("refused with ${problem.status} ${problem.code}: ${problem.detail}")
        check(problem.status == 404 && problem.code == "unknown_brain")
        check("alphabeta" in problem.available!!)
    }
}
