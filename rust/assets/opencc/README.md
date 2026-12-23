# 繁簡轉換的詞庫

取自 [opencc-js](https://github.com/nk2028/opencc-js) 1.4.2（資料來自 [OpenCC](https://github.com/BYVoid/OpenCC)），授權在 `licenses/`，安裝檔會附上。
每個 `.gz` 是一步轉換用的詞庫，內容是排序好的文字，由 `src/chinese.rs` 直接查。
要換新版詞庫，用標籤 `electron-final` 裡的 `rust/tools/gen_opencc_dicts.js` 重新產生。
