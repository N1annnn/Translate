using System.Text;

namespace LiveCaption.Core;

/// <summary>每日/月額度閘門；所有重試都必須重新預留，費用不冒充 API 帳單。</summary>
public sealed class BudgetManager(SqliteStore store, AppSettings settings, string sessionId)
{
    private readonly object _gate = new();

    /// <summary>保守估算並在網路請求前寫入預留額度；未確認單價時拒絕付費請求。</summary>
    public UsageRecord Reserve(string model, string input, double audioSeconds = 0)
    {
        lock (_gate)
        {
            if (!settings.CloudConsent) throw new InvalidOperationException("請先同意雲端資料傳輸範圍");
            if (!settings.PricesConfirmed) throw new InvalidOperationException("請先確認模型單價及預算；目前不會送出付費請求");
            double cost;
            if (audioSeconds > 0)
            {
                if (settings.PricingSpeechModel != model || settings.AudioPerMinute <= 0)
                    throw new InvalidOperationException("辨識模型價格尚未設定或模型不符");
                cost = audioSeconds / 60 * settings.AudioPerMinute;
            }
            else
            {
                if (settings.PricingTranslationModel != model || settings.InputPerMillion <= 0 || settings.OutputPerMillion <= 0)
                    throw new InvalidOperationException("翻譯模型價格尚未設定或模型不符");
                cost = (Encoding.UTF8.GetByteCount(input) + 256) * settings.InputPerMillion / 1_000_000 +
                       settings.MaxOutputTokens * settings.OutputPerMillion / 1_000_000;
            }
            var record = new UsageRecord(Guid.NewGuid().ToString("N"), sessionId, DateTimeOffset.Now, model, audioSeconds, 0, 0, cost, "reserved");
            store.ReserveUsage(record, settings.DailyBudgetUsd, settings.MonthlyBudgetUsd);
            return record;
        }
    }

    /// <summary>記錄 API 實際回傳 token；預留額不下降，避免不確定計費造成超支。</summary>
    public void Complete(UsageRecord reservation, long inputTokens, long outputTokens, string status = "completed") =>
        store.SaveUsage(reservation with { InputTokens = inputTokens, OutputTokens = outputTokens, Status = status });
}

/// <summary>額度不足不是可重試的網路錯誤。</summary>
public sealed class BudgetExceededException(string message) : Exception(message);
