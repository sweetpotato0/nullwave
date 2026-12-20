@main
enum MatrixFilterTests {
    static func main() {
        precondition(MatrixStatusFilter.all.includes(isRunning: false, isWaiting: false, isCompleted: false))
        precondition(MatrixStatusFilter.running.includes(isRunning: true, isWaiting: false, isCompleted: false))
        precondition(!MatrixStatusFilter.running.includes(isRunning: false, isWaiting: true, isCompleted: false))
        precondition(MatrixStatusFilter.waiting.includes(isRunning: false, isWaiting: true, isCompleted: false))
        precondition(!MatrixStatusFilter.waiting.includes(isRunning: true, isWaiting: false, isCompleted: false))
        precondition(MatrixStatusFilter.done.includes(isRunning: false, isWaiting: false, isCompleted: true))
        precondition(!MatrixStatusFilter.done.includes(isRunning: false, isWaiting: false, isCompleted: false))
        print("PASS overview status filter matching")
    }
}
