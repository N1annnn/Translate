using System.Diagnostics;
using System.Text;

namespace LiveCaption.Core;

/// <summary>有界的語音分段器：能量門檻只做前置篩選，Whisper 的 VAD 應再判定語音。</summary>
public sealed class AudioSegmenter(AppSettings settings)
{
    private readonly List<float> _buffer = new(320_000);
    private readonly Queue<float> _preroll = new();
    private long _sampleOffset;
    private long _segmentStart;
    private long _sequence;
    private int _silenceSamples;
    private bool _active;
    private const int Rate = 16_000;

    /// <summary>輸入任意長度的單聲道資料，以固定 20ms 區塊做分段。</summary>
    public IEnumerable<AudioSegment> Push(float[] samples)
    {
        for (int offset = 0; offset < samples.Length; offset += 320)
        {
            int count = Math.Min(320, samples.Length - offset);
            var block = samples.AsSpan(offset, count).ToArray();
            double rms = Math.Sqrt(block.Sum(x => (double)x * x) / Math.Max(1, count));
            bool voiced = rms >= settings.VoiceThreshold;
            if (!_active && voiced)
            {
                _active = true;
                _segmentStart = _sampleOffset - _preroll.Count;
                _buffer.AddRange(_preroll);
                _preroll.Clear();
            }
            if (_active)
            {
                _buffer.AddRange(block);
                _silenceSamples = voiced ? 0 : _silenceSamples + count;
            }
            else
            {
                foreach (float value in block) _preroll.Enqueue(value);
                while (_preroll.Count > 3200) _preroll.Dequeue();
            }
            _sampleOffset += count;
            if (!_active) continue;
            bool maximum = _buffer.Count >= Rate * settings.SegmentSeconds;
            bool pause = _silenceSamples >= Rate * settings.SilenceSeconds;
            if (!maximum && !pause) continue;
            if (_buffer.Count >= Rate * .25)
                yield return MakeSegment();
            if (maximum && !pause)
            {
                // 只在強制截斷的長句保留重疊；靜音結束不重播上一句。
                int keep = Math.Min(_buffer.Count, (int)(Rate * settings.OverlapSeconds));
                float[] tail = _buffer.TakeLast(keep).ToArray();
                _buffer.Clear();
                _buffer.AddRange(tail);
                _segmentStart = _sampleOffset - keep;
            }
            else
            {
                _buffer.Clear();
                _active = false;
                _silenceSamples = 0;
            }
        }
    }

    /// <summary>停止時取出最後一句；少於 250ms 的片段不送往模型。</summary>
    public AudioSegment? Flush()
    {
        AudioSegment? result = _active && _buffer.Count >= 4000 ? MakeSegment() : null;
        _buffer.Clear();
        _preroll.Clear();
        _active = false;
        return result;
    }

    /// <summary>建立不可變片段快照，序號確保字幕順序。</summary>
    private AudioSegment MakeSegment() => new(++_sequence, _segmentStart / (double)Rate,
        _sampleOffset / (double)Rate, _buffer.ToArray(), Stopwatch.GetTimestamp());
}

/// <summary>跨區塊保留相位的串流重取樣器；不累積整個工作階段音訊。</summary>
public sealed class StreamingResampler(int sourceRate, int targetRate = 16_000)
{
    private double _position;
    private float _previous;
    private bool _hasPrevious;

    /// <summary>線性內插保留一個樣本狀態；大型比例降採樣應改用平台高品質轉換器。</summary>
    public float[] Convert(ReadOnlySpan<float> input)
    {
        if (input.Length == 0) return [];
        if (sourceRate == targetRate) return input.ToArray();
        if (sourceRate <= 0 || targetRate <= 0) throw new ArgumentOutOfRangeException(nameof(sourceRate));
        float[] data = new float[input.Length + (_hasPrevious ? 1 : 0)];
        int shift = _hasPrevious ? 1 : 0;
        if (_hasPrevious) data[0] = _previous;
        input.CopyTo(data.AsSpan(shift));
        var result = new List<float>((int)(input.Length * (double)targetRate / sourceRate) + 2);
        double step = sourceRate / (double)targetRate;
        while (_position < data.Length - 1)
        {
            int index = (int)_position;
            double fraction = _position - index;
            result.Add((float)(data[index] + (data[index + 1] - data[index]) * fraction));
            _position += step;
        }
        _position -= data.Length - 1;
        _previous = data[^1];
        _hasPrevious = true;
        return result.ToArray();
    }
}

/// <summary>以記憶體 WAV 上傳音訊，預設不在磁碟保存錄音。</summary>
public static class WavAudio
{
    /// <summary>轉成標準 16-bit little-endian PCM，拒絕 NaN 以免損壞模型輸入。</summary>
    public static byte[] Encode(float[] samples, int rate = 16_000)
    {
        using var stream = new MemoryStream(44 + samples.Length * 2);
        using var writer = new BinaryWriter(stream, Encoding.ASCII, true);
        writer.Write("RIFF"u8); writer.Write(36 + samples.Length * 2); writer.Write("WAVEfmt "u8);
        writer.Write(16); writer.Write((short)1); writer.Write((short)1); writer.Write(rate);
        writer.Write(rate * 2); writer.Write((short)2); writer.Write((short)16);
        writer.Write("data"u8); writer.Write(samples.Length * 2);
        foreach (float value in samples)
            writer.Write((short)(Math.Clamp(float.IsFinite(value) ? value : 0, -1, 1) * short.MaxValue));
        return stream.ToArray();
    }
}
