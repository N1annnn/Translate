using System.Windows;
using System.Windows.Controls;
using LiveCaption.Core;
using Microsoft.Win32;

namespace LiveCaption.Windows;

/// <summary>字典與文字歷史的實際編輯、搜尋及匯出。</summary>
public sealed partial class MainWindow
{
    /// <summary>字典以 SQLite 為唯一資料來源，所有編輯都可重新讀取驗證。</summary>
    private void DictionaryPage()
    {
        _page.Children.Add(Label("依主題及設定檔管理譯名；只有原文或上下文相關詞彙會送到雲端翻譯。"));
        Field("目前翻譯使用的設定檔", _settings.DictionaryProfile, x => _settings.DictionaryProfile = x);
        var list = new DataGrid { ItemsSource = _store.GetDictionary(), IsReadOnly = true, AutoGenerateColumns = true, MaxHeight = 260, MinHeight = 130, CanUserAddRows = false, Margin = new Thickness(0, 10, 0, 10) };
        _page.Children.Add(list);
        var source = Field("原文", "", _ => { }); var target = Field("優先譯名", "", _ => { });
        var language = Field("語言碼", "ko", _ => { }); var topic = Field("主題", "偶像", _ => { }); var profile = Field("設定檔名稱", _settings.DictionaryProfile, _ => { });
        DictionaryEntry? editing = null;
        list.SelectionChanged += (_, _) => { if (list.SelectedItem is DictionaryEntry e) { editing = e; source.Text = e.Source; target.Text = e.Target; language.Text = e.Language; topic.Text = e.Topic; profile.Text = e.Profile; } };
        _page.Children.Add(Button("儲存此詞", () =>
        {
            var entry = new DictionaryEntry(source.Text, target.Text, language.Text, topic.Text, profile.Text);
            _store.UpsertDictionary(entry);
            if (editing is not null && (editing.Source != entry.Source || editing.Language != entry.Language || editing.Profile != entry.Profile)) _store.DeleteDictionary(editing);
            editing = entry; list.ItemsSource = _store.GetDictionary(); UpdateStatus("字典已保存");
        }));
        _page.Children.Add(Button("新增另一詞", () => { list.SelectedItem = null; editing = null; source.Clear(); target.Clear(); }));
        _page.Children.Add(Button("刪除選取詞", () => { if (list.SelectedItem is DictionaryEntry e) { _store.DeleteDictionary(e); list.ItemsSource = _store.GetDictionary(); editing = null; } }));
        _page.Children.Add(Button("匯入 JSON／CSV", () =>
        {
            var picker = new OpenFileDialog { Filter = "字典|*.json;*.csv" }; if (picker.ShowDialog(this) != true) return;
            foreach (var entry in DictionaryFiles.Import(File.ReadAllText(picker.FileName), Path.GetExtension(picker.FileName).Equals(".csv", StringComparison.OrdinalIgnoreCase))) _store.UpsertDictionary(entry);
            list.ItemsSource = _store.GetDictionary(); UpdateStatus("字典匯入完成");
        }));
        _page.Children.Add(Button("匯出 JSON", () => SaveText(DictionaryFiles.Export(_store.GetDictionary(), false), ".json")));
        _page.Children.Add(Button("匯出 CSV", () => SaveText(DictionaryFiles.Export(_store.GetDictionary(), true), ".csv")));
        _page.Children.Add(Button("同步字典至已連線裝置", () => { if (_sync is null) throw new InvalidOperationException("請先啟用裝置連線"); _sync.BroadcastDictionary(_store.GetDictionary()); UpdateStatus("已送出字典同步事件"); }));
    }

    /// <summary>歷史查詢上限 2,000 段；時間字幕匯出必須限定單一工作階段。</summary>
    private void HistoryPage()
    {
        _page.Children.Add(Label(_settings.SaveHistory ? "文字歷史保存已啟用。沒有保存原始音訊。" : "目前未保存新工作階段的文字；可在系統設定啟用。既有歷史仍可查詢。"));
        var query = Field("搜尋原文或譯文", "", _ => { }); var date = Field("日期篩選（yyyy-MM-dd，可留白）", "", _ => { });
        var session = Field("工作階段 ID（可留白）", "", _ => { });
        var list = new DataGrid { IsReadOnly = true, AutoGenerateColumns = false, CanUserAddRows = false, MinHeight = 280, MaxHeight = 440, Margin = new Thickness(0, 10, 0, 10) };
        foreach (var (title, name, width) in new[] { ("開始秒", "StartSeconds", 75d), ("原文", "Source", 280d), ("譯文", "Translation", 300d), ("工作階段", "SessionId", 120d) })
            list.Columns.Add(new DataGridTextColumn { Header = title, Binding = new System.Windows.Data.Binding(name), Width = width });
        IReadOnlyList<Caption> rows = [];
        void Search() { rows = _store.SearchCaptions(query.Text, date.Text.Trim(), session.Text.Trim()); list.ItemsSource = rows; }
        _page.Children.Add(Button("搜尋歷史", Search)); _page.Children.Add(list); Search();
        _page.Children.Add(Button("只顯示選取工作階段", () => { if (list.SelectedItem is Caption c) { session.Text = c.SessionId; Search(); } }));
        var export = new WrapPanel();
        foreach (string extension in new[] { ".txt", ".srt", ".vtt", ".json", ".csv" })
            export.Children.Add(Button("匯出 " + extension[1..].ToUpperInvariant(), () =>
            {
                if (rows.Count == 0) throw new InvalidOperationException("沒有可匯出的字幕");
                if (extension is ".srt" or ".vtt" && rows.Select(x => x.SessionId).Distinct().Count() != 1) throw new InvalidOperationException("SRT／VTT 請先限定單一工作階段，避免相對時間重疊");
                SaveText(CaptionExporter.Export(rows, extension), extension);
            }));
        _page.Children.Add(export);
        _page.Children.Add(Button("重新翻譯選取字幕", async () =>
        {
            if (list.SelectedItem is not Caption c) throw new InvalidOperationException("請先選取一段字幕");
            using var api = new OpenAiApi(_keys.Get, new BudgetManager(_store, _settings.Snapshot(), c.SessionId));
            await using ITranslationProvider translator = _settings.TranslationProvider switch
            { "local" => new OfflineTranslationProvider(_settings.Snapshot()), "source" => throw new InvalidOperationException("請先選擇翻譯引擎"), _ => new OpenAiTranslationProvider(api, _settings.Snapshot()) };
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(60));
            string result = await translator.TranslateAsync(c.Source, c.Language, "", _store.GetDictionary(_settings.DictionaryProfile), timeout.Token);
            _store.ReplaceCaption(c with { Translation = result, TranslationModel = translator.Name }); Search(); UpdateStatus("選取字幕已重新翻譯");
        }));
        _page.Children.Add(Button("刪除選取工作階段", () =>
        {
            if (list.SelectedItem is not Caption c) return;
            if (MessageBox.Show(this, "刪除此工作階段的所有文字歷史？此操作無法復原。", "刪除歷史", MessageBoxButton.YesNo, MessageBoxImage.Warning) == MessageBoxResult.Yes) { _store.DeleteSession(c.SessionId); Search(); }
        }));
    }
}
