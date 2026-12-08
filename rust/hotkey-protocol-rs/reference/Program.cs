using System.Text.Json;
using Segra.Hotkeys;

static byte[] Capture(Action<BinaryWriter> write)
{
    using var stream = new MemoryStream();
    using var writer = new BinaryWriter(stream);
    write(writer);
    return stream.ToArray();
}

static List<KeyBinding> ReadBindings(byte[] payload)
{
    using var reader = new BinaryReader(new MemoryStream(payload));
    return HotkeyProtocol.ReadBindings(reader);
}

static object Error(Action action)
{
    try
    {
        action();
        return new { type = "none", message = "" };
    }
    catch (Exception exception)
    {
        return new { type = exception.GetType().FullName, message = exception.Message };
    }
}

var bindings = new[]
{
    new KeyBinding(0x01020304, [0x11223344, -2]),
    new KeyBinding(-7, [0x55667788]),
};
var bindingWire = Capture(writer => HotkeyProtocol.WriteBindings(writer, bindings));
var bindingRoundTrip = ReadBindings(bindingWire[1..]);
var manyKeys = Enumerable.Range(0, 260).ToArray();
var clampedWire = Capture(writer => HotkeyProtocol.WriteBindings(writer, [new KeyBinding(9, manyKeys)]));
var manyBindings = Enumerable.Range(0, 65).Select(i => new KeyBinding(i, [])).ToArray();
var tooManyWire = Capture(writer => HotkeyProtocol.WriteBindings(writer, manyBindings));
var firedWire = Capture(writer => HotkeyProtocol.WriteFired(writer, -123456789));
var ackWire = Capture(writer => HotkeyProtocol.WriteMessage(writer, BrokerMessage.BindingsAck));
var unknownMessageWire = Capture(writer => HotkeyProtocol.WriteMessage(writer, (BrokerMessage)254));

using var unknownReader = new BinaryReader(new MemoryStream([254, 99]));
var readUnknown = (byte)HotkeyProtocol.ReadMessage(unknownReader);

Console.WriteLine(JsonSerializer.Serialize(new
{
    version = HotkeyProtocol.Version,
    brokerExeName = HotkeyProtocol.BrokerExeName,
    maxBindings = HotkeyProtocol.MaxBindings,
    pipeName = HotkeyProtocol.PipeNameForSession(42),
    writeBindingsHex = Convert.ToHexString(bindingWire),
    readBindings = bindingRoundTrip.Select(binding => new { binding.Id, binding.Keys }).ToArray(),
    clampedLength = clampedWire.Length,
    clampedPrefixHex = Convert.ToHexString(clampedWire[..18]),
    clampedKeyCount = clampedWire[9],
    clampedLastKeyHex = Convert.ToHexString(clampedWire[^4..]),
    tooManyBindingsHex = Convert.ToHexString(tooManyWire),
    firedHex = Convert.ToHexString(firedWire),
    bindingsAckHex = Convert.ToHexString(ackWire),
    unknownMessageHex = Convert.ToHexString(unknownMessageWire),
    readUnknownMessage = readUnknown,
    badCount = Error(() => ReadBindings([255, 255, 255, 255])),
    excessiveCount = Error(() => ReadBindings([65, 0, 0, 0])),
    truncatedCount = Error(() => ReadBindings([1, 0])),
    truncatedKey = Error(() => ReadBindings([1, 0, 0, 0, 1, 0, 0, 0, 1])),
    readMessageEof = Error(() => HotkeyProtocol.ReadMessage(new BinaryReader(new MemoryStream([]))))
}));
