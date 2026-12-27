using Darkroom;
using System.Text.Json;

foreach (var (seconds, expected) in new[] {
    (0, "00:00"), (3599, "59:59"), (3600, "1:00:00"), (7384, "2:03:04"), (90000, "25:00:00")
}) {
    var actual = Engine.Duration(TimeSpan.FromSeconds(seconds));
    if (actual != expected) throw new Exception($"Expected {expected}, got {actual}.");
}

// Exercise a large review payload without real exposures, WinUI or the Rust helper.
const int count = 3000;
string thumbnail = new('A', 11000);
var cards = JsonSerializer.SerializeToElement(Enumerable.Range(0, count).Select(i =>
    new { caption = $"Exposure {i+1}", jpeg = thumbnail, warning = i % 17 == 0 }));
var indexed = Engine.IndexCards(cards, CancellationToken.None);
if (indexed.Length != count) throw new Exception("Missing review cards.");
for (int i = 0; i < count; i++) {
    if (indexed[i].Caption != $"Exposure {i+1}" || indexed[i].Warning != (i % 17 == 0)
        || !indexed[i].Jpeg.ValueEquals(thumbnail))
        throw new Exception($"Review card {i+1} lost its preview, order or warning.");
}
try {
    Engine.IndexCards(cards, new CancellationToken(canceled: true));
    throw new Exception("Cancelled review kept loading.");
} catch (OperationCanceledException) { }
const string interrupted = "@scan {\"cards\":[{\"jpeg\":\"YmF";
if (Engine.ParseScan(interrupted, new CancellationToken(canceled: true)).ValueKind != JsonValueKind.Undefined)
    throw new Exception("Cancelled review accepted a partial response.");
try {
    Engine.ParseScan(interrupted, CancellationToken.None);
    throw new Exception("Unexpected truncation should fail.");
} catch (JsonException) { }
Console.WriteLine("PASS. Elapsed time, 3,000 review cards and cancellation during read and indexing.");
