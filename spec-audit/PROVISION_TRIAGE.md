# Düzyazı hüküm triyajı (T5 — GTFS Spec rozeti)

Kaynak: `spec_provisions.json` (üreteç `extract_provisions.py`). O dosya **aday** üretir;
burası her adayın hüküm olup olmadığına ve karşılanıp karşılanmadığına karar verir.

Katalog toplamı **305 aday** (sert 190 · yumuşak 115) ve **305'inin tamamı**
adjudike edildi. Bölümler tam bitirilir, yarım bırakılmaz — kalan sayısı böyle güvenilir kalır.

> **DURUM (2026-12-12): düzyazı ekseni %100 — 148/148.**
>
> ⚠️ Bu satır `spec-audit/badge_status.py` çıktısıdır ve **o betik başlığı kendisi
> denetler**: hesapladığı `n/d` ilk 20 satırda geçmiyorsa **exit 1** döner, CI kırılır.
> 🔴 Bu kapı 2026-08-07'de eklendi çünkü ÖNCEKİ hâli yetmiyordu: `STM_060` girince başlık
> 145/147'de kaldı, `EVIDENCE_BASE.md` 146/147 yazdı ve mevcut test yalnız KATALOG
> SAYISINI ("299 aday") denetlediği için sessiz kaldı — üstelik bu satırın kendisi
> "test bayatlarsa CI'ı kırar" DİYE İDDİA EDİYORDU. **Bir belgenin kapı iddiası, kapının
> varlığı demek değildir.**
>
> Seyir: 131/131 → 146/146 → 145/147 → 146/147 → 147/147 → **146/147** (iki case kaçağı ·
> iki dış denetim düzeltmesi · `STM_060` · `Pd84a0bcb` madde 5, issue #74 · **`Pfedb83cf`
> DOLAYLI→KISMİ**).
> 🔴 **SON DÜŞÜŞ BİR FALSIFIER'DAN GELDİ, sayım hatasından değil:** `Pfedb83cf`/`Pa4c60372`
> `ARC_013` üzerinden DOLAYLI sayılıyordu ama tokenizer tırnaksız alandaki `"` için hiçbir
> şey üretmiyordu. Yeni kural (`ARC_033`) tırnak yarısını ölçüyor; virgül yarısı yapısal
> olarak saptanamadığı için hüküm KISMİ oldu ve yüzde DÜŞTÜ. **Yüzdenin düşmesi kanıt
> tabanının çalıştığının işaretidir.**
> ⚠️ **%100, "spec tamamen ölçülüyor" DEMEK DEĞİLDİR** — payda bu KATALOĞUN kapsamıdır ve
> kataloğun kendisi üç turda üç kez düzeldi. Cümle bölme kaba (~%14 gürültü) ve alan tablosu
> ekseni AYRI ölçülür. Bir sonraki dış denetim paydayı yine büyütebilir; o zaman yüzde
> düşer ve bu NORMALDİR.
> Yüzde bu belgeden `spec-audit/badge_status.py` ile **hesaplanır**, elle yazılmaz.
> Aşağıdaki tur bölümleri o günkü kararları taşır; **kapanış durumu tek yerde tutulur:
> "DURUM MAKİNESİ" tablosu.**

## GÜNCEL UYGULAMA DURUMU — 2026-09-10

Bu tablo canlı çalışma durumudur. Aşağıdaki tarihsel bölümlerde geçen “açık”, “kapandı”
veya “tek kalan kalem” ifadeleri kendi tarihsel bağlamında okunmalıdır; güncel iş kuyruğu
olarak kullanılmamalıdır.

| konu | güncel durum |
|---|---|
| `TRP_032` | Parse edilemeyen `cars_allowed` değerleri raporlanıyor. |
| `RTS_013` / `RTS_018` | Parse edilemeyen continuous alanları raporlanıyor. |
| `AGN_012`, `STP_008`, `STP_013`, `STM_022`, `STM_030`, `TRP_006`, `TRP_007`, `RTS_024` | Kod düzeltildi; rule kartları güncellendi. |
| `FAR_002` | Mevcut `price` sütunundaki boş değerler raporlanıyor. |
| `FMD_002` / `FMD_003` | Enum açıklamaları ve `fare_media_name` Quality kapsamı güncellendi. |
| `TRN_017` | Eksik `record_sub_id` K2’de korunuyor. |
| `TRN_010` | K4'te `record_id` ile belirlenen trip'in `stop_sequence` değerine göre doğrulanıyor; kart, fixture ve senkron kapıları güncellendi. |
| `GGL_002` | Google'ın resmi uzantı dokümanına göre `fare_attributes.txt` → `ic_price` olarak hizalandı; kod, fixture ve kart güncellendi. |
| `agency_lang` | Yerel 830 feed korpusunda 826 `agency.txt`, 2.373 agency satırı; 463 satırda (%19,51) eksik, 54 feed etkileniyor. Bu, açık **Quality** kuyruğudur; yalnız ölçüm yapıldı, yeni notice eklenmedi. |
| linked trip | Terim/kapsam hâlâ tanımsız; mevcut hüküm KAPSAM DIŞI olarak korunuyor. Bu, açık **Quality/tanım** kuyruğudur; mesafe ölçümü ve eşik belirlenmedi. |
| timeout asimetrisi | **KAPANDI.** `ANALYZER_TIMEOUT` 420 saniyeye hizalandı ve 16. koşumda doğrulandı: korpusta **0 timeout** (15. koşumda 2). `mdb-784` 305,4 sn'de tamamlandı — eski 300 sn sınırıyla bu turda DA kesilirdi. `#2142` bu checkout'un GitHub deposunda bulunamadı. |
| `ARC_036` | 16. koşumda ilk kez ölçüldü: 4.342 feed'de **2 bulgu** (`mdb-2607`, `tdg-81618`); ikisinde de MobilityData arşivi açamıyor (`partial_internal`, exit 255). FP kapısı 200 feed'lik örneklemle kurulmuştu, korpus geneli doğruladı. |
| `TRN_016` | Kapsam `trips` ve `stop_times`'a genişledi (46 → 77 feed). Değer kümesi `(tablo, alan)` başına bir kez kuruluyor; `mdb-865`'te K4 98.420 ms → 1.041 ms. |
| ATR dedup | FK kolları (`ATR_010/011/012`) satır başına raporluyor (ölçülen bedel +25 notice). Sistemik kurallar (`ATR_001/003/009`) dosya başına tek özet + `observed_value`'da kayıt sayısı. |
| `analyzer_spec_unmapped` | 16. koşumda 0 → 2 (`SAR_003`, `ATR_012` ilk kez ateşledi — korpus kayması, kod değişikliği değil). İkisi de ham feed'e karşı doğrulandı, MD karşılıkları (`missing_required_field`, `foreign_key_violation`) deftere işlendi → tekrar **0**. |


### 16. korpus koşumu — künye (kanıt kaydı)

| | |
|---|---|
| run | `34400576914` · commit `f9a3b3a9` · MD 8.0.1 · `--today 20260820` |
| sonuç | 643/643 job, TEK denemede, 73 dk · `complete: true`, `missing_attempts: 0` |
| korpus | denenen 4.342 · indirilen 4.310 · iki validatör de temiz 4.297 · **timeout 0** |
| kod etkisi | aynı-arşiv altkümesi **3.415 feed**: 23.249.922 → 23.249.940 notice (**+18**). Oynayan tek iki kural: `TRN_016` +16, `ARC_036` +2. **Susan kural yok.** |
| korpus geneli | 36.619.570 → 40.342.307 notice; artışın ~3,59M'i timeout'tan dönen iki feed (`mdb-784`, `mdb-2014`), kalanı 916 feed'in arşiv değişimi. Kod etkisi DEĞİLDİR. |
| skorlar | score 90,04 → 90,00 · pub 98,00 → 97,98 · spec 96,87 → 96,84 · `pub_score = 100` feed 3.567 → 3.581 |
| süre/bellek | aynı-arşiv toplam süre 34,1 → 33,6 dk (regresyon yok), p95 2,07 → 1,96 s · peak RSS medyan 14 MB, >1 GB 95 feed (%2,2), >8 GB 7 |

⚠️ **Artifact repo DIŞINDA:** `/Users/tacettintezer/GTFS/run18-artifacts/` (15. koşum `run17-artifacts`).
GitHub artifact'i süresi dolunca silinir; yukarıdaki sayılar bu tablodan okunur.

🔑 **Aynı-arşiv altkümesi regresyonu maskeleyebilir.** Bu koşumda `mdb-865`'in arşivi değiştiği
için altkümeye girmedi ve `TRN_016`'nın o feed'de yarattığı **97 saniyelik** gecikme
"toplam süre −29 s" sonucunun içinde görünmedi. Süre iddiaları için aynı-arşiv ölçümü
gerekli ama YETERLİ değildir; arşivi değişen ağır feed'ler ayrıca incelenmelidir.

Bu tablo, aşağıdaki tarihsel bölümlerdeki eski BOŞLUK/KISMİ etiketlerinden önceliklidir.
Kapanan adayların güncel eşlemesi ilgili bölüm tablolarına işlendi; eski bulgu metinleri
yalnız kararın nasıl verildiğini belgelemek için tarihsel olarak korunur.

## Karar sınıfları

| sınıf | anlamı |
|---|---|
| **KANITLI** | Bir kural hükmü doğrudan ölçüyor; kod konumu yazılı. |
| **DOLAYLI** | Hüküm ihlali başka kurallar tarafından yakalanıyor ama adı konmuyor. |
| **BOŞLUK** | Hiçbir kural ölçmüyor. |
| **KAPSAM DIŞI** | Tüketici tarafını bağlar ya da betimleyicidir; feed'den doğrulanamaz. |
| **META** | Spec'in kendi terim tanımı; hüküm değil. |

---

## file-requirements (14 aday — bölümün tamamı düzyazı)

| id | hüküm | karar | dayanak |
|---|---|---|---|
| `Pc3b911a6` | Dosyalar virgülle ayrılmış metin olmalı | DOLAYLI | Ayraç virgül değilse başlık tek sütuna çöker → zorunlu sütunlar bulunamaz. ✅ **ÖLÇÜLDÜ 2026-08-06** (`integration.rs::semicolon_delimited_files_are_rejected_pc3b911a6`): noktalı virgülle ayrılmış `stops.txt` `Fatal(NoRequiredFiles)` üretiyor. Eskiden bu yol ölçülmemişti ve yalnız kod okumasına dayanıyordu; dış denetim paya sayılan bir çıkarımın test edilmemiş olduğunu gösterdi → ölçüldü. |
| `P71943a6f` | Tüm dosya ve alan adları büyük/küçük harfe DUYARLIDIR | **KANITLI** | 🔴 **Bu cümle 2026-08-07'ye kadar KATALOGDA HİÇ YOKTU** (issue #81): modal taşımıyor (`must`/`shall` yok), tarama modal-güdümlüydü, dolayısıyla ne adjudike edilebiliyordu ne de öksüz sayılabiliyordu — payda onu hiç görmedi. Ölçülen davranış: **dosya adı** yanlış case (`Stops.txt`) → `ARC_004` yolu, **Fatal `NoRequiredFiles`** (yani yanlış-case dosya zorunlu dosya SAYILMIYOR); **zorunlu sütun** yanlış case (`STOP_ID`) → `ARC_025` (zorunlu sütun yok) + `ARC_017` (bilinmeyen sütun); opsiyonel sütunda yalnız `ARC_017`. Testler: `integration.rs::case_sensitivity_*`. |
| `Pd59e5eaa` | İlk satır alan adlarını içermeli | DOLAYLI | Başlık yerine veri satırı varsa zorunlu sütunlar bulunamaz → `ARC_025` (ya da Fatal). ✅ **KANIT ÇİFTİ ÖLÇÜLDÜ 2026-08-07** (issue #87): `integration.rs::first_line_must_be_a_header_pd59e5eaa` — ihlalli girdi (başlıksız dosya) + **KONTROL girdisi** (başlıklı aynı içerik sessiz). Kanıt `spec-audit/dolayli_evidence.tsv`'de makine-okunur ve `badge_status.py` kapısı eksikse exit 1 verir. Hüküm hâlâ DOLAYLI: ihlali adlandıran kural yok, komşu kural üzerinden ölçülüyor. |
| `P28e9ee8a` | Alan değerleri sekme/CR/LF içermemeli | **KANITLI** | `ARC_030` — `k1_parse.rs:535` doc yorumu spec cümlesini birebir alıntılıyor; `ARC_021`'den ayrımı orada gerekçeli. |
| `Pfedb83cf` | Tırnak/virgül içeren değerler tırnak içine alınmalı | **KANITLI** | ✅ **2026-12-04.** Dosyada görülebilen ihlallerin ikisi de ölçülüyor: tırnaksız virgülün açtığı fazla sütun (`ARC_012`, kritik) ve yanlış yazılmış tırnak (`ARC_033`). ⚠️ **Sınır:** sondaki seçimli sütunu yazılmamış bir satırda (`S1,41.0,29.0,Otogar,Merkez`) virgül sütun sayısını bozmaz. Dosya o zaman iki ayrı değer taşır, hiçbirinde virgül yoktur ve baytlar geçerli bir satırla aynıdır: şart dosyada çiğnenmez, üreticinin niyeti farklıysa bu bir içerik hatasıdır. Virgülden sonra fazladan ara varsa `DQ_016` uyarır. Önceki hüküm kısmiydi; spec metni yeniden okunarak değişti. |
| `Pa4c60372` | Değer içindeki her tırnak bir tırnakla kaçırılmalı | **KANITLI** | `ARC_033` — kapanış tırnağından sonra ayraç yerine karakter gelmesi tam olarak bu ihlaldir (`"Broadway"Ave`), ayrıca tırnaksız alandaki tırnak da yakalanır. Eski `ARC_013` dayanağı YANLIŞTI (o kural yalnız KAPANMAMIŞ tırnağı görür). Karar tokenizer'da verilir: `"12"" Street"` (geçerli) ile `12" Street` (ihlal) ayrıştırıldıktan sonra AYNI değeri üretir. |
| `Pd6bc0278` | Alan değerleri HTML etiketi, yorum veya kaçış dizisi içermemeli | **KANITLI** | `ARC_032` (`0ed19f93`). ⚠️ **İKİ TURDA genişletildi (issue #79).** (1) Etiket listesi 26 addan **HTML5'in TAMAMINA**; `<script>`, `<section>`, `<iframe>`, `<style>` kuraldan kaçıyordu. (2) **5. denetim turu entity tarafını çürüttü:** altı ad tanınıyordu (`nbsp amp lt gt quot apos`) ve `&copy;`, `&reg;`, `&euro;`, `&mdash;` kaçıyordu. Entity tablosu artık **ÜRETİLMİŞ** — WHATWG `entities.json`, 2.125 ad + noktalı virgülsüz de geçerli 106 eski ad; kaynak URL'i ve SHA-256 üretilen dosyada, sürüklenme CI'da.
🔴 **6. denetim (issue #79) etiket tarafını da çürüttü:** liste ELLE yazılmıştı ve "HTML5'in TAMAMI" deniyordu; `svg`/`math` eksikti. Artık ÜRETİLİYOR (`gen_html_elements.py`: WHATWG dizini ∪ yabancı içerik kökleri ∪ eskimiş elemanlar — iki ek kümenin gerekçesi üreticide, drift CI'da). Ayrıca ad sınırı denetimi eklendi: `<svg-yok>` artık "svg" sayılmıyor (tireli ad = özel eleman).
**Kalan kalıntı (ölçülmüş, KANITLI'yı düşürmüyor):** liste KAPALIDIR — uydurma bir ad (`<TBD>`, `&Tire;`) HTML DEĞİLDİR, dolayısıyla hükmün konusu da değildir. Deseni serbest bırakmak gerçek metni yakalardı: `K.A.Wheel&Tire;` korpusta ölçüldü. Ölçüm: 20 feed · 54.076.644 hücre · noktalı virgülsüz eski entity 0 · bulgu farkı 0. |
| `P5f591221` | Fazladan boşluklar kaldırılmalı *(soft)* | **KANITLI** | `DQ_016` (Orta·Quality) — dosya başına tek özet. Yumuşak hüküm, Quality sınıfı: doğru eşleşme. |
| `P536c3b95` | Her satır CRLF veya LF ile bitmeli | **KANITLI** | `ARC_026` (Quality→**Spec**, #96) — `k1_parse.rs:943`. |
| `Pf79a5cc1` | Dosyalar UTF-8 kodlanmalı; BOM kabul edilir *(soft)* | **KANITLI** | `ARC_003` (kodlama hatası) + `ARC_010` (BOM bilgisi). BOM'un kabul edilirliği `strip_bom` ile korunuyor. |
| `P78b1b3e8` | Tüm dosyalar birlikte zip'lenmeli | **KANITLI** | `ARC_001` — açılamayan arşiv. |
| `Pc0951256` | Dosyalar doğrudan kökte olmalı, alt klasörde değil | **KANITLI** | `ARC_024`. Tek üst klasöre sarılmış feed'ler `detect_wrapped_root` ile bilinçli tolere edilir → [[project_wrapped_root_tolerance]]. |
| `P33d5b079` | Yolcuya görünen metinler Mixed Case olmalı *(soft)* | KISMİ | `DQ_018` all-caps ölçüyor ama kapsamı dar (`stop_id` scope). Route adları ve headsign'lar kapsam dışı. |
| `Pf6b6138a` | Kısaltmalardan kaçınılmalı *(soft)* | **KAPSAM DIŞI** | "St." kısaltma mı gerçek ad mı ayrımı sözlük işi; spec'in kendisi istisna tanıyor ("JFK Airport"). Yanlış pozitif oranı kabul edilemez. |

## field-types (8 aday)

| id | hüküm | karar | dayanak |
|---|---|---|---|
| `P9ca98eaa` | Renk değerinde baştaki `#` bulunmamalı | **KANITLI** | `is_hex_color_6` (`common.rs:243`) `len()==6` şartı koyar → `#FF0000` (7) reddedilir. `RTS_006`/`RTS_007`. |
| `Pa6731197` | Parasal hesaplar decimal tipiyle yapılmalı *(soft)* | **KAPSAM DIŞI** | Tüketici yazılımını bağlar, feed içeriğini değil. |
| `P43b15497` | Yalnız yazdırılabilir ASCII önerilir *(soft)* | **KAPSAM DIŞI** | `ARC_021` kontrol/yazdırılamaz karakterleri yakalar ama geçerli Unicode'u **bilinçli** muaf tutar (VBB Almanca metin kararı). Spec'in ASCII tavsiyesi bundan daha dardır ve uygulanmıyor — doğru karar. Spec'in ASCII tavsiyesini ölçmek her Latin-dışı feed'i uyarır; `ARC_021`'in daha geniş kalması BİLİNÇLİ ürün kararıdır. 📌 **§'Yumuşak KISMİ'ler (22)' triyajında karara bağlandı; buraya YAZILMADIĞI için ayrıştırıcı KISMİ okumaya devam ediyordu — makine-okunur hâle getirildi.** |
| `P698baeb3` | "unique ID" etiketli alan dosya içinde benzersiz olmalı | **KANITLI** | `DQ_021` (genel birincil-anahtar kuralı) + varlık düzeyi ikizleri. |
| `P86b889a8` | Latitude −90.0 ≤ x ≤ 90.0 | **KANITLI** | `stops.rs:213` (`STP_003`) + `shapes.rs:375` (`SHP_002`). |
| `P7e9096c8` | Longitude −180.0 ≤ x ≤ 180.0 | **KANITLI** | `stops.rs:255` (`STP_004`) + `shapes.rs:414` (`SHP_003`). |
| `P8681b6f4` | Text tipi insan tarafından okunabilir olmalı | KISMİ | `ARC_021` yaklaşık ölçer. "İnsan okunabilir" makine tanımı yoktur; daha ileri gitmek yanlış pozitif üretir. |
| `P5f72fb5a` | URL `http://` veya `https://` içeren fully qualified URL olmalı **ve özel karakterler doğru kaçırılmış olmalı** | **KANITLI** | Şema yarısı `cfd8f7d4`. ⚠️ **KAÇIRMA yarısı 2026-08-07'ye kadar KANITSIZDI (issue #80):** `Url::parse` toleranslıdır ve girdiyi NORMALİZE eder — ölçüldü: `a b`→`a%20b`, `a"b`→`a%22b`, `a<b>`→`a%3Cb%3E`, `a\b`→`a/b`, hatta BOZUK `%zz` olduğu gibi kabul ediliyordu. Artık `url_escaping_ok` çıplak özel karakterleri ve bozuk yüzde kaçışını reddediyor. 🔴 **5. denetim turu bu kalıntıyı da çürüttü (issue #80):** "ASCII dışı bilinçli kabul" bir ÜRÜN TOLERANSIYDI, spec ölçüsü değil. Hükmün atıf yaptığı W3C URI belgesi (ve RFC 3986) URI'yi ASCII olarak tanımlar; çıplak `ü` **kaçırılmamış** demektir. `url_strict_ok` artık spec'in ölçüsünü uyguluyor; ayrı bir toleranslı predikat EKLENMEDİ (çağıranı olmayacaktı ve iki ölçüyü belirsizleştirirdi). Yüzde kodlanmış eşdeğer (`g%C3%BCzergah`) ve punycode alan adı GEÇERLİDİR. Ölçüm: 20 feed · 12.897 URL — çıplak özel karakter 0 · bozuk yüzde kaçışı 0 · **ASCII dışı 0** · bulgu farkı 0. 🔴 **6. denetim (issue #92) bu KANITLI'yı bir kez daha çürüttü:** predikat doğru ölçüyordu ama **kırpılmış vekil değeri** görüyordu — `" https://example.com "` sert kuralı karşılamıyor sanılıyordu, oysa susuyordu. Alan artık HAM okunuyor (`get_lexical_field`); varlık teşhisi (`"   "` = eksik alan) ayrı okumada. Ölçüm: `mdb-892`'de 137 boşluklu `route_url` → +137 `RTS_005`, hepsi gerçek pozitif. |

## locations.geojson (6 aday)

| id | hüküm | karar | dayanak |
|---|---|---|---|
| `Pd84a0bcb` | Her poligon OpenGIS Simple Features 6.1.11'e göre geçerli olmalı | **KANITLI** | `LOC_011` maddelerin tamamını ölçüyor. Madde 1/3/4 + delik kapsaması 08-06/07'de; **madde 5 (iç kısmın bağlantılılığı) 2026-08-07'de TAMAMLANDI (issue #74)**: ölçüt "iki ring iki noktada dokunuyor" özel hâlinden **ring temas grafiğinde ÇEVRİM**e çevrildi (birlik-bulma), ring'in kendine teması öz-döngü olarak eklendi. Temas taraması köşe + köşe-kenar biçiminde eksiksizdir: iki doğru parçası ikisinin de içinde kalan bir noktada buluşuyorsa ya kesişir (`rings_cross`) ya doğrusal örtüşür (uçları köşedir). ⚠️ Ring yönü BİLİNÇLİ ölçülmüyor: 6.1.11 yönelim şart koşmaz (o kural RFC 7946 §3.1.6'nın serileştirme kuralıdır) — ölçmek `PTH_017` hatasını tekrarlardı. ⚠️ Ölçüm: `locations.geojson` taşıyan 6 korpus feed'i HEAD ve yeni kodla koşuldu, bulgu farkı **0**; ilk uygulama 3 feed'de yanlış pozitif vermişti (ardışık üç kez yinelenen köşe). |
| `P2f283161` | Dosya bir FeatureCollection içermeli | **KANITLI** | `LOC_001` — `k1_parse.rs:1460`. |
| `P7f589103` | Her Feature'ın `id`'si olmalı | **KANITLI** | `LOC_003`. |
| `P042ba79f` | `id`, stop_id / geojson id / location_group_id genelinde benzersiz olmalı | **KANITLI** | `XFL_031` — `k4_cross_ref.rs:3816`; spec cümlesi doc yorumunda birebir alıntılı, üç kaynak da taranıyor. |
| `Pf7585903` | Feature'lar tablodaki anahtarları taşımalı *(soft)* | **KANITLI** | `LOC_008` (type) · `LOC_009` (properties) · `LOC_010` (coordinates). |
| `P1afc582a` | `location_group_id` aynı isim alanında benzersiz olmalı | **KANITLI** | `XFL_031` (aynı kural, hükmün location_groups tarafı). |

---

## Bulgular

### 1. `looks_like_url` şema kontrolü yapmıyor — **BOŞLUK** (`P5f72fb5a`)

Spec: *"URL - A fully qualified URL that includes http:// or https://."*
Kod: `looks_like_url(v) = Url::parse(v).is_ok()` (`k2/common.rs:200`) — şemayı **hiç** kontrol etmez.

Ölçüldü (geçici probe, sonra geri alındı):

```
http://a.com        -> true      mailto:info@a.com   -> true   ← spec'e göre geçersiz
https://a.com       -> true      ftp://a.com/x       -> true   ← spec'e göre geçersiz
www.example.com     -> false     foo:bar             -> true   ← spec'e göre geçersiz
a.com               -> false     javascript:alert(1) -> true   ← spec'e göre geçersiz
                                 file:///etc/passwd  -> true   ← spec'e göre geçersiz
```

Etki alanı: `agency_url` · `agency_fare_url` · `stop_url` · `route_url` · `booking_url` ·
`info_url` · `attribution_url` · `feed_publisher_url` — URL biçimi ölçen her kural.

⚠️ Bu bir yanlış-**negatif**: bugün sessiz kalıyor, düzeltilince yeni bulgu üretecek. Yönü
önemli — geçerli feed'i yayından alıkoymuyor, yani `PTH_017` sınıfı bir hata değil. Ama
`javascript:` şemasının yolcuya görünen bir alanda geçerli sayılması yalnız spec ihlali değil,
tüketici tarafında zararlı bir değer.

**Yapılmadı, bilinçli:** düzeltmeden önce gerçek feed'lerde kaç `mailto:`/şemasız değer
olduğu ölçülmeli. Korpus koşusu kullanıcı kararıdır ([[feedback_no_feed_tests]]); statik
tarama yeterli olabilir ama başlık tuzağına dikkat.

### 2. HTML etiketi / yorum / kaçış dizisi hiç ölçülmüyor — **BOŞLUK** (`Pd6bc0278`)

Spec: *"Field values must not contain HTML tags, comments or escape sequences."*
Kod tabanında karşılığı yok — `ARC_021` kontrol karakterlerini, `ARC_030` sekme/satır sonunu
ölçer; ikisi de `<b>` veya `&nbsp;` görmez.

Bu hüküm sert (`must not`) ve alan tablosunda hiç görünmez, yani bugünkü 302 atomun
tamamen dışında. Gerçek bir kural adayı; yanlış pozitif riski düşünülmeli (`&` içeren meşru
ad, `<` içeren metin).

### 3. Kataloğun kör noktası: modal taşımayan hükümler

`file-requirements` bölümünde **"All file and field names are case-sensitive."** cümlesi var.
Bu bir hükümdür ama `must`/`shall`/`Required` taşımadığı için katalog onu **yakalamıyor**.
Üreteç modal-tabanlıdır ve bu sınıfı yapısal olarak kaçırır.

Yani 246 sayısı bir **alt sınırdır**, tam payda değil. Rozet cümlesi kurulurken bu
açıkça yazılmalı; "246 hükmün N'si" demek, katalogun kendi kör noktasını gizler.

---

---

# 2. tur — `stop_times.txt` (43 aday, tamamı)

⚠️ Bu tur, üretecin **alan adı taşımaması** yüzünden önce yapılamadı: "Required for
timepoint=1" hem `arrival_time` hem `departure_time` altında geçer ve karşılıkları farklı
kurallardır. Üreteç düzeltildi (`a8cc7354`), katalog 246 → **273 aday**.

## Sert hükümler (26)

| id | alan | hüküm | karar | dayanak |
|---|---|---|---|---|
| `P9c00a4c1` | arrival_time | İlk ve son durakta zorunlu | **KANITLI** | `STM_015` (ilk) + `STM_016` (son), ikisi de Kritik·Spec. |
| `P63ebcd1c` | arrival_time | `timepoint=1` için zorunlu | **KANITLI** | `STM_047`. |
| `P7d083b18` | departure_time | `timepoint=1` için zorunlu | **KANITLI** | `STM_047` (aynı kural iki alanı birlikte denetler). |
| `P9fb3b94e` | arrival_time | Flex penceresi varken yasak | **KANITLI** | `STM_037`. |
| `P5c565dc7` | departure_time | Flex penceresi varken yasak | **KANITLI** | `STM_037`. |
| `P22458c92` | stop_id | Referans verilen yer durak/platform olmalı (`location_type` 0 veya boş) | **KANITLI** | `STP_012` — `k4_cross_ref.rs:567`. |
| `Pc13251f4` | stop_id | `location_group_id` ve `location_id` yoksa zorunlu | **KANITLI** | `STM_041` (üçünün karşılıklı dışlaması). |
| `Pf4e87f1d` | stop_id | Diğer ikisi tanımlıysa yasak | **KANITLI** | `STM_041`. |
| `P1c390f1f` | location_group_id | `stop_id`/`location_id` varken yasak | **KANITLI** | `STM_041`. |
| `P51a00951` | location_id | `stop_id`/`location_group_id` varken yasak | **KANITLI** | `STM_041`. |
| `P845d30d4` | stop_sequence | Değerler sefer boyunca artmalı, ardışık olmak zorunda değil | **KANITLI** | Tek kanıt `STM_032` (**Spec**, #97'de Quality'den taşındı). Satırlar denetimden önce sequence'a göre sıralandığı için bu görünümde değerler azalamaz; hükmü ihlal edebilecek tek durum EŞİTLİKTİR, yani hüküm "(trip_id, stop_sequence) benzersiz"e indirgenir — spec bunu ikinci kez `stop_times.txt` başlığında ("Primary key (trip_id, stop_sequence)") söyler. 🔴 **`STM_036` ATFI KALDIRILDI (#97):** o kural DOSYA SIRASINI ölçer (MD `unsorted_stop_times`, INFO) ve değerleri düzgün artan geçerli feed'lerde de ateşler — hükmün kanıtı olamaz. ✅ **İzin tarafı da doğrulandı:** ardışık olmayan `stop_sequence`'e ateşleyen kural YOK — spec'in açık iznini ihlal etmiyoruz (`PTH_017` sınıfı hata aranıp bulunamadı). |
| `Pc12c3c45` | start_pickup_drop_off_window | `location_group_id`/`location_id` tanımlıysa zorunlu | **KANITLI** | `STM_039`. |
| `P2de6ce3d` | end_pickup_drop_off_window | Aynı koşul | **KANITLI** | `STM_039`. |
| `Pe9ff5c29` | start_…_window | Diğer pencere tanımlıysa zorunlu | **KANITLI** | `STM_039` (çift eksikliğini de tek pencereyi de kapsar). |
| `P5409e4cb` | end_…_window | Aynı | **KANITLI** | `STM_039`. |
| `Pa99a9040` | start_…_window | `arrival_time`/`departure_time` tanımlıysa yasak | **KANITLI** | `STM_037` (hükmün ters yönü, aynı çelişki). |
| `Pd63bf170` | end_…_window | Aynı | **KANITLI** | `STM_037`. |
| `P56388e97` | pickup_type | Pencere varken `pickup_type=0` yasak | **KANITLI** | `STM_051`. |
| `P4280b626` | drop_off_type | Pencere varken `drop_off_type=0` yasak | **KANITLI** | `STM_052`. |
| `P19ab03d5` | continuous_pickup | Pencere varken 1/boş dışı yasak | **KANITLI** | `STM_054`. |
| `Pf1672264` | continuous_drop_off | Pencere varken 1/boş dışı yasak | **KANITLI** | `STM_055`. |
| `Pf2eca25e` | shape_dist_traveled | `stop_sequence` ile artmalı; ters seyahat göstermemeli | **KANITLI** | `STM_056` (artmıyor) + `STM_030` (negatif/sayı değil). |
| `P8df924de` | stop_id | Seferde hizmet verilen tüm duraklar `stop_times.txt`'te kayıtlı olmalı | **KAPSAM DIŞI** | Feed'den doğrulanamaz: hangi durağa gerçekte hizmet verildiği ancak dış bilgiyle bilinir. Eksik kaydı "eksik" diye gören bir ölçüm yok. |
| `P97d265ec` | location_group_id | Aynı hüküm, location group tarafı | **KAPSAM DIŞI** | Aynı gerekçe. |
| `P301db728` | location_id | Aynı hüküm, GeoJSON tarafı | **KAPSAM DIŞI** | Aynı gerekçe. |
| `Pe1d776e1` | stop_headsign | Birden çok satırda geçersiz kılmak için değer her satırda tekrarlanmalı | **KAPSAM DIŞI** | Alanın nasıl kullanılacağını anlatan betimleyici cümle; ihlal edilebilir bir yasak koymuyor. |

## Yumuşak hükümler (17)

Aynı tavsiye birden çok alanın açıklamasında tekrar eder; alan adı kimliğe girdiği için
her biri ayrı satırdır (spec metni gerçekten her alanın altında tekrar yazar).

| id | alan | tavsiye | karar |
|---|---|---|---|
| `Peaccedd4` · `P07ae073c` | arrival_time · departure_time | Ayrı zaman yoksa ikisi aynı olmalı | **KAPSAM DIŞI** — koşul ("ayrı zaman yoksa") feed'den doğrulanamaz: iki alanın aynı olması niyeti göstermez. `STM_034` yalnızca tek alanın boş olduğu satırları denetler. 📌 **§'Yumuşak KISMİ'ler (22)' triyajında karara bağlandı; buraya YAZILMADIĞI için ayrıştırıcı KISMİ okumaya devam ediyordu — makine-okunur hâle getirildi.** |
| `Pc6b3be8f` | timepoint | Zamanı olan her kayıtta `timepoint` dolu olmalı | **KANITLI** — `STM_050` (sütun var ama satırda boş). |
| `Pd0952f0f` · `Pd6d4d60e` | arrival_time · departure_time | Kesin zaman yoksa `timepoint=0` ile tahmini zaman verilmeli | **KANITLI** — `STM_050` yakınsıyor. `STM_050` bu hükmü ölçer. 📌 **§'Yumuşak KISMİ'ler (22)' triyajında karara bağlandı; buraya YAZILMADIĞI için ayrıştırıcı KISMİ okumaya devam ediyordu — makine-okunur hâle getirildi.** |
| `P7c96867d` | shape_dist_traveled | Döngü/iç içe geçen hatlarda önerilir | KISMİ — `STM_017` mesafe eksikliğini ölçer, döngü koşuluna bakmaz. |
| `P71243b3e` | pickup_booking_rule_id | `pickup_type=2` iken önerilir | **KANITLI** → `STM_059` (`bb10592b`). |
| `P504bde32` | drop_off_booking_rule_id | `drop_off_type=2` iken önerilir | **KANITLI** → `STM_059` (`bb10592b`). |
| `Pc45300d2` | stop_headsign | Tüm sefer boyunca aynıysa `trips.trip_headsign` kullanılmalı | KISMİ — `TRP_020` komşu alanı ölçüyor; birebir değil. |
| `P5c5b9def` | — | Tüketici ara kayıtları yok saymalı | **KAPSAM DIŞI** — tüketiciyi bağlar. |
| `Pf991d0a1` · `Pf400fbfa` · `P95949c3b` | stop_id · location_group_id · location_id | Tüketici seyahati mümkün varsaymalı | **KAPSAM DIŞI** — tüketiciyi bağlar. |
| `P1db24034` · `P42feba23` · `Pb3167e34` | stop_id · location_group_id · location_id | Talep-üzerine hizmet, hizmetin sunulduğu sırayla referanslanmalı | **KAPSAM DIŞI** — gerçek hizmet sırası feed dışı bilgi. |
| `P02809a76` | — | Örnek sayfasına atıf | **META** — hüküm değil, belge atfı. |

## Bulgu 4: `STM_040` spec'in koşulunu değil, başka bir koşulu ölçüyor

Spec `pickup_booking_rule_id` için *"Recommended when pickup_type=2"* der (ve `drop_off_type=2`
için ikizini). `STM_040` ise **Flex penceresi varken** booking rule eksikliğini ölçüyor
(`k2/stop_times.rs:1571` — `has_any_window && pbr_raw.is_empty() && dobr_raw.is_empty()`).

İkisi farklı popülasyon: `pickup_type=2` ("ajansı telefonla arayın") Flex penceresi olmadan da
kullanılır — klasik dial-a-ride. O satırlarda bugün hiçbir şey söylenmiyor.

Yumuşak hüküm olduğu için karşılığı **Quality** sınıfına gider, `Spec` değil — `PTH_017`
dersinin doğrudan uygulaması. Kural yazılmadı; `STM_040`'ı genişletmek mi yeni kural mı
sorusu sonraya bırakıldı, çünkü `STM_040`'ın kendi koşulu da meşru ve ikisini tek kuralda
birleştirmek `emit_identity` kapısını düşürebilir.
→ **SONUÇ: `STM_059` KARDEŞ kural olarak yazıldı** (`bb10592b`, issue #69).

---

# 3. tur — `stops.txt` (22) + `routes.txt` (15), ikisi de tamamı

## stops.txt

| id | alan | hüküm | karar | dayanak |
|---|---|---|---|---|
| `P2d2a4fe2` | stop_id | Üç kaynak genelinde benzersiz | **KANITLI** | `XFL_031` (1. turda `P1afc582a` ile aynı hüküm, `stops` tarafı). |
| `P2d5798e5` | stop_name | `location_type` 0/1/2 için zorunlu | **KANITLI** | `STP_003`. |
| `Pe929fc21` · `Pdb1fcb2a` | stop_lat · stop_lon | Aynı üç tip için zorunlu | **KANITLI** | `STP_006` · `STP_007`. |
| `Pae80c9ab` | parent_station | `location_type` 2/3/4 için zorunlu | **KANITLI** | `STP_011`. |
| `P84671c38` · `P9963363e` | parent_station | İstasyonda boş olmalı / yasak | **KANITLI** | `STP_036` (aynı hükmün iki cümlesi). |
| `Pac2e68e4` | stop_access | Geçerli değerler 0/1 | **KANITLI** | `STP_026`; `STP_024` yalnız K2 compatibility parse aralığını ölçer. |
| `Paa26a036` | stop_access | İstasyon/giriş/düğüm için yasak | **KANITLI** | `STP_043` — `k4_cross_ref.rs:669` `bad_type` kolu. |
| `Pb9ee0cd1` | stop_access | `parent_station` boşsa yasak | **KANITLI** | `STP_043` — aynı yerin `no_parent` kolu. |
| `P66bbc659` | stop_url | agency/route URL'sinden farklı olmalı *(soft)* | **KANITLI** | `STP_034` · `STP_035`. |
| `P1904b638` · `P0deb828b` | stop_lat · stop_lon | Koordinat yolcunun bindiği yer olmalı | **KAPSAM DIŞI** | Sert cümle ama feed dışı gerçeğe atıf; koordinatın "doğru yer" olduğu doğrulanamaz. `GEO_009` yalnız shape'ten sapmayı ölçer, farklı olgu. |
| `P4dec6139` | stop_name | Ajansın yolcuya gösterdiği adla eşleşmeli *(soft)* | **KAPSAM DIŞI** | Basılı tarife/dış kaynak bilgisi gerekir. |
| `P2f98361b` | stop_name | Boarding area'da biniş alanının adı olmalı *(soft)* | KISMİ | `STP_041` alt durak/üst istasyon ad ilişkisini ölçer; boarding area'ya özel değil. |
| `P4aab119d` | location_type | Giriş birden çok istasyona aitse veri sağlayıcı birini parent seçmeli | **KAPSAM DIŞI** | Şema zaten tek `parent_station` alanı verir → ihlal edilemez; cümle modelleme rehberi. |
| `P740a5096` · `Pb857b7b0` · `Pa5a48cf2` | stop_access | Girişten erişilmeli; pathway varsa kullanılmalı; tüketici yön üretmeli | **KAPSAM DIŞI** | Tüketici davranışını bağlar. Pathway erişilebilirliği PTH_031/PTH_012 kapsamındadır. |
| `P8cb6a9cc` | stop_code | Yolcuya sunulan kodu olmayan yerlerde **boş bırakılmalı** *(soft)* | **KAPSAM DIŞI** ⚠️GERİLİM | Bir durağın yolcuya sunulan kodu OLUP OLMADIĞI feed'den bilinemez — boşluğun kendisi tek kanıttır, ve o hem uyumu hem ihlali gösterir. Karar makine-okunur etiket taşımadığı için `badge_status.py`'nin yumuşak paydasından SESSİZCE düşüyordu (2026-08-06 orphan denetimi yakaladı). Gerilim ayrıntısı Bulgu 5'te. |
| `P3af6af7b` · `Pb24eacd3` | platform_code | Yalnız tanımlayıcı olmalı; "platform"/"track" kelimesi geçmemeli *(soft)* | **KANITLI** → `STP_044` (`509c5b54`). | |

## routes.txt

| id | alan | hüküm | karar | dayanak |
|---|---|---|---|---|
| `P5545f72a` | agency_id | Çoklu ajans varsa zorunlu | **KANITLI** | `AGN_011` (08-02'de `fare_attributes`'u da kapsayacak şekilde genişletildi). |
| `P38ea8952` | agency_id | Aksi hâlde önerilir *(soft)* | **KANITLI** | `RTS_025` (Quality) — tavsiye/norm ayrımı doğru kurulmuş. |
| `P58b03291` · `Pd236e553` | route_short_name · route_long_name | Biri boşsa diğeri zorunlu | **KANITLI** | `RTS_003` (tek kural, iki alan; `field` artık boru konvansiyonuyla ikisini de yazıyor). |
| `P16dc75b8` | route_short_name | 12 karakterden uzun olmamalı *(soft)* | **KANITLI** | `RTS_010` — eşik `char_len > 12` (`routes.rs:89`), spec'le birebir. `RTS_021` ayrıca Google'ın 6 karakterlik eşiğini ölçer. |
| `P067f2da6` · `Pe69f3d33` | route_color · route_text_color | Yeterli kontrast olmalı *(soft)* | **KANITLI** | `RTS_008` — `wcag_contrast_ratio` (`common.rs:247`). |
| `P9068b265` · `P0003b8f1` | continuous_pickup · continuous_drop_off | Flex penceresi varken 1/boş dışı yasak | **KANITLI** | `RTS_028` (08-03'te Interop→**Spec**; otorite MD paritesi değil spec'tir). |
| `P419062b4` | network_id | `route_networks.txt` veya `networks.txt` varsa yasak | **KANITLI** | `XFL_019` — iki kolu da denetler. |
| `P69d68d06` | cemv_support | Fare dosyalarıyla çelişki olmamalı | **KAPSAM DIŞI** | 🔴 **#96'da düşürüldü (önce kanıtlı sayılıyordu).** Cümle bir ÖNCELİK kuralıdır: çelişki hâlinde hangi değerin geçerli olduğunu TÜKETİCİYE söyler, feed'e bir yasak koymaz. Çelişkili bir feed bu cümleyi İHLAL ETMEZ — cümle çelişkiyi öngörür ve çözer. `XFL_027` artık yalnızca skor dışı Info/Interop precedence bildirimi olarak kalır. |
| `P803cfa49` | cemv_support | Yalnız tüm hizmetler cEMV kabul ediyorsa bildirilmeli *(soft)* | **KAPSAM DIŞI** | `XFL_029` yakınsıyor; "tüm hizmetler" koşulu ölçülmüyor. "tüm hizmetler cEMV kabul ediyorsa" koşulu feed'den doğrulanamaz. 📌 **§'Yumuşak KISMİ'ler (22)' triyajında karara bağlandı; buraya YAZILMADIĞI için ayrıştırıcı KISMİ okumaya devam ediyordu — makine-okunur hâle getirildi.** |
| `P6802b122` | route_short_name | Kısa hizmet tanımı varsa önerilir *(soft)* | **KAPSAM DIŞI** | `RTS_003` yalnız ikisinin birden boş olmasını ölçer. "kısa hizmet tanımı VARSA" koşulu feed'den doğrulanamaz. 📌 **§'Yumuşak KISMİ'ler (22)' triyajında karara bağlandı; buraya YAZILMADIĞI için ayrıştırıcı KISMİ okumaya devam ediyordu — makine-okunur hâle getirildi.** |
| `P86914315` | cemv_support | Çakışmada `routes.cemv_support` geçerlidir | **KAPSAM DIŞI** | Öncelik kuralı — tüketiciye hangi değeri okuyacağını söyler, ihlal edilebilir bir yasak koymaz. |
| `P69d3a653` | route_sort_order | Küçük değerli hatlar önce gösterilmeli *(soft)* | **KAPSAM DIŞI** | Görüntüleme davranışı. `RTS_029` alanın geçerliliğini ölçer, sıralama beklentisini değil. |

---

## Bulgu 5: `STP_022` spec'in tavsiyesiyle ters yönde çalışıyor

Spec `stop_code` için: *"This field should be left empty for locations without a code presented
to riders."* Yani **kodu olmayan yerde boşluk doğru davranıştır.** `STP_022` ise eksikliği
bildiriyor (`k2/stops.rs:130` — `stop_code.is_none() && is_stop_or_station`).

⚠️ **Bu `PTH_017` sınıfı bir hata DEĞİL, çünkü sınıfı doğru:** `STP_022` Orta·**Quality**.
R1 kapısı saf `Spec ∧ Kritik` olduğu için hiçbir feed'i yayından alıkoymuyor, ve Quality
"üretici kalitesi sinyali" demek — spec ihlali iddiası değil. Kural bilinçli bir üretici
tavsiyesi olarak duruyor.

Yine de defterlenmesi gerekiyordu: spec bir alanın boş olmasını **açıkça meşru** sayarken
biz onu eksiklik diye raporluyoruz. Sınıf bunu meşrulaştırıyor, ama kart metni bu nüansı
taşımalı — aksi hâlde kullanıcı düzeltilmesi gerekmeyen bir şeyi düzeltir.

**Yapılmadı:** `STP_022`'ye dokunulmadı. Sınıfı doğru, davranışı bilinçli.

## Bulgu 6: `platform_code` hiç ölçülmüyor — **BOŞLUK** (soft)

Spec iki tavsiye yazar: değer yalnız platform tanımlayıcısı olmalı, ve *"platform"* / *"track"*
(veya feed dilindeki karşılığı) kelimesi **içermemeli**.

`platform_code` kod tabanında hiç geçmiyor — ne parse ediliyor ne ölçülüyor. İlginç olan,
**aynı olgunun `stop_name` için ölçülüyor olması**: `STP_040` "durak adı gereksiz stop/station
sözcüğü içeriyor" der. Desen mevcut, dil listesi mevcut, yalnız bu alana uygulanmamış.

Yumuşak hüküm → karşılığı **Quality**. Kural yazılmadı; `STP_040`'ın sözcük listesi
`platform`/`track` için genişletilebilir mi, yoksa ayrı kural mı — sonraya bırakıldı.
→ **SONUÇ: `STP_044` AYRI kural olarak yazıldı** (`509c5b54`) — `STP_040` opt-in, bu değil.

---

# 4. tur — `transfers.txt` (18) + `pathways.txt` (14)

## transfers.txt

| id | alan | hüküm | karar | dayanak |
|---|---|---|---|---|
| `P8e01aabc` · `P2f6c441c` | from_stop_id · to_stop_id | `transfer_type` boş/0/1/2/3 ise zorunlu | **KANITLI** | `TRF_001` · `TRF_002`. |
| `P985bdc2c` · `Pf42894d6` | from_stop_id · to_stop_id | `transfer_type` 4/5 ise durak (`location_type=0`) olmalı | **KANITLI** | İki kuralın **birleşimi** tam: `TRF_021` her zaman 2/3/4'ü yasaklar (`k4_cross_ref.rs:1799`), `TRF_015` 4/5'te ayrıca 1'i yasaklar (`:1820`). Geriye yalnız 0/boş kalır. Kod yorumu ayrımı gerekçelendiriyor. |
| `P8423efa1` · `P4139d9ac` | from_trip_id · to_trip_id | `transfer_type` 4/5 ise zorunlu | **KANITLI** | `TRF_014` (in-seat aktarma için sefer yok). |
| `P0fa71358` · `P585a24d4` · `P134a2d40` · `P446972ca` | from/to_route_id · from/to_trip_id | İkisi birlikte tanımlıysa trip route'a ait olmalı | **KANITLI** | `TRF_017` (sefer aktarması yanlış hat). 🔎 **#96 kanıt-sınıfı denetimi (2026-08-09):** `TRF_017` Interop'tan **Spec**'e taşındı — hüküm normatif (*"the trip_id must belong to the route_id"*); MD paritesi kuralın ŞEKLİNİ belirler, SINIFINI değil. Cümlenin "trip_id öncelik alır" kısmı öncelik kuralı → ihlal edilemez. |
| `P35e92ee9` | transfer_type | 5 = ardışık seferler arası in-seat aktarma yasak | **META** | 🔴 **#96'da düşürüldü (önce kanıtlı sayılıyordu).** Bu bir ENUM DEĞERİ TANIMIDIR: `transfer_type=5` yazan feed bir şey ihlal etmez, değerin ne anlama geldiğini bildirir. Bir alt satırdaki `P320bcb49` (min_transfer_time tanımı) aynı gerekçeyle zaten META — aynı ölçüt uygulandı. |
| `P04a7709e` | transfer_type | Yolcu araçtan inip yeniden binmeli | **KAPSAM DIŞI** | 🔴 **#96'da düşürüldü (önce kanıtlı sayılıyordu).** Cümlenin öznesi YOLCUDUR; feed'den doğrulanabilir bir içerik kısıtı değildir. ⚠️ Eski atıf `TRF_015`/`TRF_019` zaten hükmü ölçmüyordu: `TRF_015` linked-trip aktarmada İSTASYON referansını, `TRF_019` farklı `route_type`'ı ölçer. İkisi de yerinde kalır, bu hükmün kanıtı değildir. |
| `Pd69ec0d5` | transfer_type | Geçerli değerler 0/empty…5 *(soft biçimde yazılmış)* | **KANITLI** | `TRF_004`. |
| `P320bcb49` | min_transfer_time | Saniye cinsinden, aktarmaya izin verecek süre | **META** | Alanın tanımı; ihlal edilebilir bir yasak koymuyor. Değer geçerliliği `TRF_005`/`TRF_010`. |
| `P4eb0f714` | min_transfer_time | Tipik yolcunun yürümesine yetmeli *(soft)* | **KANITLI** | `TRF_020` (gereken yürüme hızı çok yüksek) + `TRF_011` (mesafe uzak). |
| `P64ae76a9` | — | Aynı sefer çifti için eşit özgüllükte iki transfer olmamalı *(soft)* | **KANITLI** | `TRF_012` (yinelenen aktarma) + `TRF_016` (çelişkili koşul). |
| `Pf8c9263a` | — | Linked trips ile `block_id` çelişirse linked trips geçerlidir | **KAPSAM DIŞI** | Öncelik kuralı — tüketiciye hangisini okuyacağını söyler. |
| `P44a6984b` | — | n-to-n devamlılıkları her iki kısıtı da sağlamalı | KISMİ ⚠️ | `TRF_016` çelişkili koşulu ölçüyor ama bu cümlenin bağlamı (spec'in devamlılık örneği) tek başına muğlak. **Kaba cümle bölmenin sınırı** — hüküm gövdesi önceki cümlelerde. |

## pathways.txt

| id | alan | hüküm | karar | dayanak |
|---|---|---|---|---|
| `Pc8bfc111` | is_bidirectional | Çıkış kapısı (`pathway_mode=7`) çift yönlü olamaz | **KANITLI** | `PTH_016`. |
| `Pde6fb4a5` | — | "No locked platforms": pathway'i olan istasyonda her platform/boarding area bir girişe zincirle bağlı olmalı | **KANITLI** | `PTH_012` (Interop→**Spec**, #96) — `k6_analytics.rs:7240`; iç içe modelleme (platform → boarding area) hesaba katılıyor (`:7287`). |
| `Pcc725763` | max_slope | Yalnız yürüme yolu (1) ve yürüyen bant (3) ile kullanılmalı *(soft)* | **KANITLI** | `PTH_028` (08-03'te `PTH_017`'den ayrıldı — tavsiye/norm ayrımı). |
| `P3eeff781` | length | Walkway (1), fare gate (6), exit gate (7) için önerilir *(soft)* | **KANITLI** | `PTH_025` — koşul `matches!(pathway_mode, Some(1 \| 6 \| 7))` (`pathways.rs:70`), spec'le **birebir**. |
| `P707340ae` | stair_count | Merdiven (`pathway_mode=2`) için önerilir *(soft)* | **KANITLI** | `PTH_008` (feed düzeyi özet; yürüme yolu sayılmıyor). |
| `P24907079` | pathway_mode | 6 = ödeme kanıtı gereken alana geçiş | **META** | Enum değerinin tanımı. Geçerlilik `PTH_023`. |
| `P41bda33f` · `P5b7bc846` · `P3aa1cfdf` | — | Pathway varsa tüm bağlantılar tanımlı sayılmalı; sarkan konum olmamalı; platformun tüm boarding area'larına atanmalı *(soft)* | **KANITLI** | `PTH_012` (erişilemez) + `PTH_019` (dead-end generic node). |
| `P6863d663` | stair_count | Tahminse kat başına ~15 basamak varsayılmalı *(soft)* | **KAPSAM DIŞI** | Üreticiye tahmin yöntemi öneriyor; feed'den doğrulanamaz. |
| `P16572364` | signposted_as | Metin tabelada yazdığı gibi olmalı *(soft)* | **KAPSAM DIŞI** | Fiziksel tabela bilgisi gerekir. Uzunluk `PTH_018`. |
| `Pd498d7a2` | min_width | Genişlik 1 metreden azsa önerilir *(soft)* | **KAPSAM DIŞI** | Alan boşken gerçek genişlik bilinmediği için koşul değerlendirilemez — mantıksal olarak ölçülemez tavsiye. |
| `Pd21dea02` | traversal_time | Yürüyen bant (3), yürüyen merdiven (4), asansör (5) için önerilir *(soft)* | **KANITLI** → `PTH_029` (`509c5b54`). | |
| `P2264440d` | — | Platformun boarding area'ları varsa platforma pathway atanmamalı | **KANITLI** → `PTH_030` (`62571264`). | |

---

## Bulgu 7: `traversal_time` tavsiyesi ölçülmüyor — **BOŞLUK** (soft)

Spec `traversal_time` için *"recommended for moving sidewalks (3), escalators (4) and
elevator (5)"* der. Kodda `PTH_007` var ama o **değer varsa geçerliliğini** ölçüyor
(`parse_positive_u32`, `pathways.rs:76`) — eksikliği değil.

Bu, `length` için `PTH_025`'in yaptığı işin birebir analoğudur ve `PTH_025`'in koşulu
spec'le tam örtüşüyor (`pathway_mode` 1/6/7). Aynı desen `stair_count` için de var
(`PTH_008`). Üç öneri alanından ikisi ölçülüyor, `traversal_time` atlanmış.

Yumuşak → Quality. Kural şekli hazır: `PTH_025` deseninin `pathway_mode` 3/4/5 kopyası.

## Bulgu 8: Boarding area varken platforma pathway atanması — **BOŞLUK**

Spec, platformun boarding area'ları modellendiğinde pathway'lerin **boarding area'lara**
bağlanmasını ister ve ekler: *"In such cases, the platform must not have pathways assigned."*
Bu sert bir yasak (`must not`).

Kod bu modellemeyi **tolere ediyor** — `k6_analytics.rs:7287` iç içe yapıda asıl pathway
düğümünü çözerken platform ve boarding area'yı birlikte değerlendiriyor — ama platforma
pathway atanmasını **yasak olarak ölçmüyor**.

⚠️ Kural yazılmadan önce ölçülmeli: bu modelleme vahşi doğada yaygınsa yeni kural gürültü
üretir. `PTH_014`/`PTH_026` komşu olguları ölçüyor, çakışma riski var.

---

# 5. tur — `translations.txt` (17) + `booking_rules.txt` (16)

## translations.txt

| id | alan | hüküm | karar | dayanak |
|---|---|---|---|---|
| `P7c9deec0` · `P5885e3d5` · `P20d92e6a` | record_id · record_sub_id · field_value | `table_name=feed_info` ise yasak | **KANITLI** | `TRN_013`. |
| `Pcc1b72af` · `P65f312f1` | record_id · record_sub_id | `field_value` tanımlıysa yasak | **KANITLI** | `TRN_009`. |
| `P608c78cf` | field_value | `record_id` tanımlıysa yasak | **KANITLI** | `TRN_009` (aynı karşılıklı dışlama). |
| `Pdc0b679c` · `Pf93f15ba` | record_id · field_value | Diğeri boşsa zorunlu | **KANITLI** | `TRN_015` (08-02'de eklendi; `table_name` geçersizse susacak şekilde daraltılmıştı). |
| `Pcf0597aa` | record_id | Tablonun birincil anahtarının ilk/tek alanı olmalı | **KANITLI** | `TRN_004` (record_id bulunamadı) — çözümleme birincil anahtar üzerinden. |
| `P7c7134fe` · `P4adfb063` · `P502d68a6` | field_name · record_id · record_sub_id | Diğer tiplerdeki/tablolardaki alanlar çevrilmemeli *(soft)* | **KANITLI** | `TRN_011` (field_name çevrilebilir değil) + `TRN_002`. 🔧 **2026-09-14: iki kuralın yüklemi hükme oturtuldu.** Hüküm TÜR eksenindedir; `TRN_002` el yapımı bir izinli ad listesine, `TRN_011` de alan adında parça aramaya soruyordu. 18. koşumda kuralları ateşleyen 18 feed'in `translations.txt`'lerinin TAMAMI arşivden okundu: `TRN_002`'nin 1.958 bulgusunun 58'i, `TRN_011`'in 50 bulgusunun 50'si yanlış pozitifti (`stops::stop_code` Text, `feed_info::feed_contact_url` URL). `TRN_002` `Kritik·Spec` olduğu için üç feed'i tek başına yayın kapısında tutuyordu. Artık `TRN_002` alanın VARLIĞINI (`known_columns`), `TRN_011` de TÜRÜNÜ (üretilmiş `spec_fields.json` tablosu) sorar. Önem ve sınıf değişmedi: bulguların %97'si gerçek. |
| `P2c840d38` | field_value | Alan tam olarak `field_value`'daki değere sahip olmalı | KISMİ | `TRN_016` artık ham satır taşıyan tabloların yanı sıra `trips.trip_headsign`, `trips.trip_short_name` ve `stop_times.stop_headsign` typed/indexed değerlerini de karşılaştırıyor. Desteklenmeyen tablolar (ör. `attributions`) ve alanlar kapsam dışında kaldığı için hüküm genelde hâlâ KISMİ. |
| `Pf3f9b74e` · `P95d8f3ea` | record_id · record_sub_id | Tablo başına önerilen kullanım listesi *(soft)* | **META** | Rehber tablosu; `TRN_004`/`TRN_014` zaten yapıyı denetliyor. |
| `P403cf2f3` | field_value | `record_id` yerine alternatif kullanım *(soft)* | **META** | Alanın ne işe yaradığını anlatıyor. |
| `P9373b1fa` | record_sub_id | `table_name=stop_times` **ve** `record_id` tanımlıysa **zorunlu** | **KANITLI** → `TRN_017` (`62571264`). | |

## booking_rules.txt

| id | alan | hüküm | karar | dayanak |
|---|---|---|---|---|
| `Pffdf614c` | prior_notice_duration_min | `booking_type=1` için zorunlu | **KANITLI** | `BKR_007`. |
| `P075bfafe` | prior_notice_duration_min | Aksi hâlde yasak | **KANITLI** | İki kural bölüşüyor: `BKR_012` `booking_type=2` kolunu (`booking_rules.rs:172`), `BKR_004` `booking_type=0` kolunu (`:144`, tüm prior_notice alanları birlikte). Kod yorumu bölüşmeyi açıkça yazıyor. |
| `P9cf0fc58` | prior_notice_duration_max | `booking_type` 0 ve 2 için yasak | **KANITLI** | `BKR_005` (type=2) + `BKR_004` (type=0) — aynı bölüşme. |
| `P3bb1febc` · `Pc17af87b` | prior_notice_last_day | `booking_type=2` için zorunlu, aksi yasak | **KANITLI** | `BKR_008` + `BKR_001` (`btype != 2 && has_last_day`, yani 0 ve 1'i birlikte kapsar). |
| `P64e8ffb7` · `P7d35adee` | prior_notice_last_time | `last_day` tanımlıysa zorunlu, aksi yasak | **KANITLI** | `BKR_009` + `BKR_013`. |
| `P285e1ced` | prior_notice_start_day | `booking_type=0` için yasak | **KANITLI** | `BKR_004`. |
| `P5db20825` · `Pa2eda5e0` | prior_notice_start_time | `start_day` tanımlıysa zorunlu, aksi yasak | **KANITLI** | `BKR_010` + `BKR_003`. |
| `P1d4947e7` · `Pd78aeee0` | prior_notice_service_id | `booking_type=2` ile opsiyonel, aksi yasak | **KANITLI** | `BKR_014`. |
| `Pe467fc5a` · `P7dbb186e` | prior_notice_last_day · last_time | Kodlama örneği ("1 gün önce 17:00'ye kadar") | **META** | Örnek; ihlal edilebilir bir yasak koymuyor. |
| `P3b3a8cc2` | message | Yolcuya iletilecek asgari bilgiyi taşımalı | **META** | Alan tanımı. |
| `P5a5cced5` | prior_notice_start_day | `booking_type=1` iken `prior_notice_duration_max` tanımlıysa **yasak** | **KANITLI** → `BKR_024` (`62571264`). | |

---

## Bulgu 9: Yanlış alarm verecektim — kod yorumu zaten cevaptı

`BKR_012` yalnız `btype == 2` denetliyor, oysa spec *"Required for booking_type=1. **Forbidden
otherwise**"* der — `booking_type=0` da yasak demektir. İlk okumada boşluk sandım.

Kuralın kendi doc yorumu cevabı yazıyordu: *"type=0 kolu BKR_004'te (tüm prior_notice alanları)
— burada tekrar edilmez."* Ve `booking_rules.rs:144` gerçekten `btype==0 && (has_duration_min ||
has_duration_max || has_last_day || …)` denetliyor. Aynı bölüşme `BKR_005` için de geçerli.

**Ders (tekrar):** MD/parite listelerinin %38'i yanlış alarmdı; burada da grep sonucuna bakıp
"eksik" demek üzereydim. **Kuralın doc yorumu, kuralın kapsamı hakkındaki ilk kaynaktır** —
bu repoda yorumlar spec cümlesini ve bölüşmeyi düzenli olarak yazıyor.

## Bulgu 10 (tarihsel): `record_sub_id` gereklilik yönü ölçülmüyordu — **KAPANDI → `TRN_017`** (`P9373b1fa`)

Spec iki yönlü hüküm koyar:
- **Yasak:** `stop_times` dışındaki tablolarda `record_sub_id` kullanılamaz → `TRN_014` ✅
  (`translations.rs:229` — `table_name != "stop_times" && record_sub_id.is_some()`).
- **Zorunlu:** `table_name=stop_times` **ve** `record_id` tanımlıysa `record_sub_id` gerekir →
  **o tarihte ölçülmüyordu; güncel kod bunu `TRN_017` ile raporluyor.**

`stop_times.txt`'in birincil anahtarı bileşiktir (`trip_id` + `stop_sequence`); `record_id`
yalnız ilk alanı taşır, `record_sub_id` ikincisini. İkincisi olmadan çeviri **hangi satıra**
ait olduğunu söyleyemez — çözümlenemeyen değil, **belirsiz** bir referans.

Sert hüküm (`Conditionally Required`). Bu tarihsel boşluk `TRN_017` ile kapatıldı; `TRN_014`
stop_times dışındaki yasak kolunu korur.

## Bulgu 11 (tarihsel): `start_day` / `duration_max` çakışması ölçülmüyordu — **KAPANDI → `BKR_024`** (`P5a5cced5`)

Spec: `prior_notice_start_day` *"Forbidden for booking_type=1 if prior_notice_duration_max is
defined."* Yani aynı gün rezervasyonda üst süre sınırı varken başlangıç günü çelişkilidir.

`prior_notice_duration_max` o tarihte kodda yalnız üç yerde geçiyordu
(`booking_rules.rs:129/137/157`) ve hiçbiri `start_day` ile ilişkilendirilmiyordu. Güncel
`BKR_024` bu ilişkiyi ölçer. (Eskiden komşu sayılan `BKR_002`, spec'te bulunmayan
bir eşlik şartı dayattığı için 2026-09-19'da emekli edildi.)

Sert hüküm. Bu tarihsel boşluk `BKR_024` ile kapatıldı; `BKR_005` komşu hükmü ayrı
olarak korur.

---

# 6. tur — Fares ailesi (44 aday, dokuz dosya)

Bu ailenin en belirgin özelliği: **sert hükümlerin büyük kısmı tüketici algoritmasıdır.**
Spec, fare_leg_rules ve fare_transfer_rules bölümlerinde ücretin nasıl **sorgulanacağını**
adım adım anlatır ("filtrele, tam eşleşme ara, yoksa boş girdilere bak") ve bunları `must`
ile yazar. Bunlar bağlayıcıdır ama **veriyi değil tüketiciyi** bağlar — feed'den doğrulanamaz.

| id | alan | hüküm | karar | dayanak |
|---|---|---|---|---|
| `P99885c9f` | transfer_count | Leg grupları farklıysa yasak | **KANITLI** | `FTR_010`. |
| `P706ade03` | transfer_count | Leg grupları aynıysa zorunlu | **KANITLI** | `FTR_009` (koşul `fare_transfer_type`'a değil grup eşitliğine bağlı — 06-17'de MD notice tanımıyla düzeltilmişti). |
| `Pc2fcfe46` | duration_limit_type | `duration_limit` tanımlıysa zorunlu | **KANITLI** | `FTR_011`. |
| `P4882cfae` | duration_limit_type | `duration_limit` boşsa yasak | **KANITLI** | `FTR_007`. |
| `P14538146` | duration_limit | Süre sınırı yoksa boş olmalı | **META** | Tautoloji; ihlal edilebilir bir durum tanımlamıyor. Değer geçerliliği `FTR_006`. |
| `P9cee47a9` | leg_group_id | Aynı giriş (`leg_group_id` hariç) birden çok leg grubuna ait olamaz | **KANITLI** | `DQ_021` — `k6_analytics.rs:4051`, altı alanlık bileşik anahtarı (`network_id\|from_area_id\|to_area_id\|from_timeframe_group_id\|to_timeframe_group_id\|fare_product_id`) birebir denetliyor. Spec'in birincil anahtarı zaten `leg_group_id` içermiyor. |
| `Pdb20f308` · `P1efa6e43` | from_network_id · to_network_id | Biri varsa diğeri de olmalı | **KANITLI** | `FLJ_001` · `FLJ_002`. ⚠️ Korpusta `fare_leg_join_rules.txt` taşıyan feed YOK → gerçek veri kanıtı yok. |
| `P278f9cc2` · `Pd90f72d8` | from_stop_id · to_stop_id | Biri varsa diğeri de zorunlu | **KANITLI** | `FLJ_003` · `FLJ_004` (aynı uyarı). |
| `Pe15614d2` | agency_id | Çoklu ajans varsa zorunlu | **KANITLI** | `AGN_011` — 08-02'de tam bu hüküm için `fare_attributes`'a genişletilmişti. |
| `P31c88c29` · `P71c9ce23` | payment_method | Ödemenin ne zaman yapılacağını belirtir; 1 = binişten önce | **KANITLI** | `FAR_004` (enum geçerliliği) + `FAR_011` (eksik). Cümleler enum tanımı. |
| `Pa586fe5b` | — | Aynı `timeframe_group_id` + `service_id` için örtüşen aralık olamaz | **KANITLI** | `TFR_005` (Interop→**Spec**, #96 — *"There must not be overlapping time intervals"* normatif). |
| `P6fa9925a` · `P4f2430ed` · `P8cc81b88` · `P7b4083a2` | start_time · end_time | Biri varsa diğeri zorunlu, aksi yasak | **KANITLI** | `TFR_007` (tek kural, çift yönlü). |
| `P1d9a0191` | is_default_fare_category | Bir `fare_product_id` için tam bir varsayılan kategori olmalı | **KANITLI** | `RCT_006`, birden fazla uygun kategori için default sayısının tam olarak 1 olmasını denetler; hem hiç default olmamasını hem de birden fazla default olmasını raporlar. |
| `P79f202e6` | rider_category_id | Aynı hüküm, `fare_products` tarafı | **KANITLI** | `RCT_006`. `fare_products.rider_category_id` uygun kategorileri belirler; boş değer default değil, tanımlı kategorilerin tümüne uygunluk anlamına gelir. |
| `P152c436d` | is_default_fare_category | Varsayılan kategori tanımı *(soft)* | **META** | Geçerlilik `RCT_003`. |
| `P32e7117f` | fare_media_name | Kart (2) ve mobil uygulama (4) için önerilir *(soft)* | **KANITLI** | `FMD_003` — koşul birebir. |
| `Pc29f644f` | agency_id | Aksi hâlde önerilir *(soft)* | **KANITLI** | `RTS_025`'in `routes` için yaptığını `fare_attributes` için yapan kural yok. Yumuşak, Quality; düşük değer. ⚠️ Bu satırdaki eski gerekçe BAYAT: `FIN_013` ("fare_attributes.agency_id önerilen ama eksik") tam bu hükmü ölçüyor. 📌 **§'Yumuşak KISMİ'ler (22)' triyajında karara bağlandı; buraya YAZILMADIĞI için ayrıştırıcı KISMİ okumaya devam ediyordu — makine-okunur hâle getirildi.** |
| `Pcc091079` | contains_id | Bölge örneği ("c sınıfı 5, 6, 7 bölgelerinden geçer") | **META** | Örnek. Geçerlilik `FRL_005`. |
| `P8cf7f90f` · `P3c1a4156` | — | V1 ve V2 birlikte bulunabilir; tüketici birini seçmeli, V2 tercih edilmeli *(soft)* | **KAPSAM DIŞI** | Tüketiciyi bağlar. |
| `Pbf8f7f62` | — | Belirtilmemişse ajans saat dilimi kullanılmalı *(soft)* | **KAPSAM DIŞI** | Tüketici çözümlemesi. |
| `P346477ee` · `P08611e2a` | from/to_timeframe_group_id | Saat dilimi çözümlemesinde kalkış/varış durağı kullanılmalı *(soft)* | **KAPSAM DIŞI** | Tüketici çözümlemesi. |
| `Pa13f977d` · `P25918782` · `P4e4360f8` · `P203b24af` · `Pbbc4e012` | — | fare_leg_rules sorgulama algoritması (filtrele → tam eşleşme → boş girdiler) | **KAPSAM DIŞI** | Sert (`must`) ama tüketici algoritması. |
| `P4dead8a8` · `P34b16ddb` · `P2b1854d3` · `Pb6d9a2c2` · `Pe8b16d97` | — | fare_transfer_rules sorgulama algoritması | **KAPSAM DIŞI** | Aynı gerekçe. |
| `P9a687aee` · `P801d96f0` · `P9bb795c0` · `P66fe5cb3` | — | fare_leg_join_rules eşleştirme algoritması | **KAPSAM DIŞI** | Aynı gerekçe. |
| `P38cd4e78` | amount | Tutar, para biriminin ISO 4217 ondalık basamak sayısını taşımalı | **KANITLI** → `FPD_007` (`9beb1282`). | ⚠️ 2026-09-11: `FAR_013` kanıt listesinden ÇIKARILDI. Hüküm `fare_products.amount` içindir; `FAR_013` aynı şartı `fare_attributes.price`'a benzeşimle taşıyordu ve o alan için spec'te HİÇ hüküm yok. Kural silinmedi, `Bilgi·Quality`'ye indirildi. |

---

## Bulgu 12 (tarihsel): ISO 4217 ondalık basamak sayısı ölçülmüyordu — **KAPANDI → `FPD_007`** (`P38cd4e78`)

Spec: *"The currency amount must contain the number of decimal places specified by the norm
ISO 4217 for the accompanying Currency code."*

O tarihte kodda **para birimi kodunun** geçerliliği ölçülüyor (`FPD_003`, `FAR_003` — üç harfli
ISO 4217 listesi) ama **minor-unit tablosu yoktu**: `grep -rn "4217\|decimal_digits\|minor_unit"`
yalnız hata mesajlarını buluyor.

Somut ihlaller: `JPY 100.00` (yen'in ondalığı 0), `USD 2.5` (2 basamak olmalı: `2.50`),
`KWD 1.5` (dinar 3 basamak). Bunlar o tarihte sessiz geçiyordu; güncel `FPD_007` ve
`FAR_013` aynı biçim ölçümünü `fare_attributes.price` için yapıyor **ama hükmün kanıtı DEĞİLDİR**
(2026-09-11 kararı, aşağıda).

Sert hüküm. Bu tarihsel boşluk, üretilmiş ISO 4217 minor-unit tablosu ve dosya başına özet
emisyon kullanan `FPD_007` ile kapatıldı — **yalnız `fare_products.amount` için.**

### ⚠️ 2026-09-11 DÜZELTMESİ: `FAR_013` bu hükmün kanıtı SAYILAMAZ

16. korpus koşumunun `analyzer_spec_md_absent` taraması (394 feed) üç şeyi ortaya çıkardı:

1. **Hüküm bu alan için yazılı değil.** `P38cd4e78`'in bölümü `fare_products`, alanı `amount`.
   `fare_attributes` bölümünde ondalıkla ilgili hüküm YOK; `price`/`currency_type` için spec'te
   hiç cümle yok (ayrıştırıcı sıfır sonuç döndürüyor). Alan tipleri de ayrı:
   `amount` = **Currency amount** (ondalık şartı tipin özelliği) · `price` = **Non-negative float**.
2. **"100× fiyat hatası" gerekçesi ÇÜRÜDÜ.** Eksik basamak (`2.8` USD) aynı tutardır. Fazla
   basamak (`100.50` JPY) da geçersiz değildir: sıfır basamak nakit kademesini söyler, bir ücretin
   o kademeden hassas hesaplanması hata değil. Gerçek 100× riski `150` gibi değerlerdedir
   (150 sent mi 150 dolar mı) ama kural bunu AYIRT EDEMEZ → sinyal eyleme dönüşmüyor.
3. **MD burada hakem DEĞİL.** `invalid_currency_amount` 11 feed, örneklerin hepsi
   `fare_products.txt::amount`. 394 feed'in **hiçbirinde Fares V2 yok**, yani MD'nin kuralı
   yapısal olarak ateşleyemez. Sessizliği "temiz" değil "bakacak kuralım yok" demek.

**Karar:** kural silinmedi, `Dusuk·Spec` → **`Bilgi·Quality`** (`ProjectQuality` otoritesi).
`Bilgi` ağırlığı 0.0 → hiçbir skora ceza yok; ölçülen etki: `spec_score` ort. **+1,86**,
`quality_score` ort. **−1,01**, genel `score` ort. **+0,54**, `pub_score` **0 feed** değişiyor
(kural Kritik olmadığı için yayın kapısını hiç görmüyordu). `analyzer_spec_md_absent` **580 → 186**.

⚠️ `FPD_002`/`FAR_002` yalnız negatif/sayısal olmayan değeri ölçüyor; bu farklı bir olgu.

## Bulgu 14: `agency_lang` VARLIK tavsiyesi — ÖLÇÜLDÜ, KURAL YAZILMADI (`P7ae1fa9d`)

16. korpus koşumunun 5. ekseni. Hüküm: *"Should be provided to help GTFS consumers choose
capitalization rules and other language-specific settings for the dataset."* (`soft`)

Dört ölçüm aynı yöne bakıyor ve hiçbiri kural yazmayı desteklemiyor:

1. **Spec alanı `Optional` işaretliyor**, `Recommended` DEĞİL (`spec_fields.json` →
   `agency.txt::agency_lang`, `presence: Optional`). Karşılaştırma: `routes.agency_id` ve
   `fare_attributes.agency_id` gerçekten `Conditionally Required`/`Recommended`.
2. **MD hiç bildirmiyor.** `missing_recommended_field` 1.226 feed'de 90.458 kez ateşliyor;
   örneklerinde `agency_lang` **0** kez geçiyor (en sık: `fare_attributes::agency_id` 790,
   `routes::agency_id` 428, `feed_info::feed_end_date` 254). MD spec'in işaretine uyuyor.
3. 🔑 **HÜKMÜN GEREKÇESİ BİZDE KARŞILIKSIZ.** Cümle "harf kuralları" diyor; bizim harf kuralımız
   `DQ_018` ve dili HİÇ kullanmıyor. Yüklem kod-noktası başına çalışıyor
   (`k6_analytics.rs::is_all_caps` → `is_alphabetic()` + `is_uppercase()`), bu yüzden kaseti
   olmayan yazı sistemlerinde (Japonca, Çince, Korece, Arapça, İbranice) `is_uppercase()` false
   döner ve kural doğru biçimde SESSİZ kalır. Türkçe `ı`/`İ` de doğru çalışır. `agency_lang`
   bilinse kuralın davranışı DEĞİŞMEZDİ → tavsiyenin bizde tüketicisi yok.
4. **Dil bilgisi zaten başka yerde zorunlu:** `feed_info.txt::feed_lang` `Required`. `agency_lang`
   o varken yedek sinyal.

Ölçülen eksiklik: 2.373 agency satırının 463'ü boş (**%19,51**), 54 feed. Hacim küçük ve
`Kalite` sınıfında bile skora ceza yazmanın gerekçesi yok.

⚠️ **`FAR_013` dersi burada uygulandı** (aynı gün, `f7105108`): spec'in `Optional` dediği bir
alanın eksikliğini bulgu saymak, spec'in kurmadığı bir iddiayı ürüne sokmaktır. Orada kuralı
`Bilgi·Quality`'ye indirdik; burada kural HİÇ YAZILMADI.

## Bulgu 13: İkinci yanlış alarm da kod okumasıyla önlendi

`P9cee47a9` için "leg grubu benzersizliği ölçülmüyor" diyecektim — `fare_leg_rules.rs`'te
benzersizlik araması boş döndü. Ama olgu `DQ_021`'de, **dosya bazında değil genel birincil
anahtar kuralı olarak** (`k6_analytics.rs:4051`), ve altı alanlık bileşik anahtarı birebir
yazıyor.

Bu, aynı oturumda `BKR_012`'den sonra **ikinci** yanlış alarm denemesi. İkisinin de deseni
aynı: **hükmün karşılığı, aradığım dosyada değil genel bir kuralda.** `grep` dosya bazlı
düşünmeye itiyor; bu repoda `DQ_021` gibi çapraz kurallar tam bu boşlukları kapatıyor.

---

# 7. tur — kalan 57 aday (on iki bölüm)

## agency.txt · attributions.txt · frequencies.txt · levels.txt · location_groups.txt

| id | alan | hüküm | karar | dayanak |
|---|---|---|---|---|
| `P5a1c0ffc` | agency_id | Birden çok ajans varsa zorunlu | **KANITLI** | `AGN_014`. |
| `Pb135ca49` | agency_id | Aksi hâlde önerilir *(soft)* | **KANITLI** | `AGN_011` (`FIN_013` ile birlikte). |
| `Pf27a2fd0` | agency_timezone | Çoklu ajansın hepsi aynı saat dilimini taşımalı | **KANITLI** | `AGN_005` (Quality→**Spec**, #96 — *"each must have the same agency_timezone"* normatif). |
| `Pbb82f19e` | agency_phone | Çevrilebilir metin izinli, başka açıklama **yasak** | **KANITLI** | ✅ **2026-12-04:** `AGN_020` (Spec). Harfler, numara ülkesinin numara planına göre onlarsız tamsa ve tuş karşılığı geçerli bir numara vermiyorsa açıklamadır (`phone.rs`, libphonenumber 9.0.45 verisi). Ölçüm: 26.800 geçerli harfli numarada 0 yanlış uyarı; açıklamalı 4.038 numaranın 3.737'si yakalanıyor, kalanlar yazıldığı gibi çevrilebiliyor. Eski kanıt `AGN_007` (Quality) biçim denetimi olarak duruyor. |
| `P130f8673` | agency_email | Yolcunun ulaşabileceği doğrudan adres olmalı *(soft)* | **KAPSAM DIŞI** | `AGN_009` biçimi ölçer; "doğrudan temas noktası" doğrulanamaz. "doğrudan temas noktası" bir e-postadan makine ile doğrulanamaz. 📌 **§'Yumuşak KISMİ'ler (22)' triyajında karara bağlandı; buraya YAZILMADIĞI için ayrıştırıcı KISMİ okumaya devam ediyordu — makine-okunur hâle getirildi.** |
| `P722127e8` · `P3005b227` | cemv_support | `routes.cemv_support` önceliklidir; fare dosyalarıyla çelişmemeli | **KAPSAM DIŞI** | 🔴 **#96'da düşürüldü (önce kanıtlı sayılıyordu).** Cümle bir ÖNCELİK kuralıdır: çelişki hâlinde hangi değerin geçerli olduğunu TÜKETİCİYE söyler, feed'e bir yasak koymaz. Çelişkili bir feed bu cümleyi İHLAL ETMEZ — cümle çelişkiyi öngörür ve çözer. `XFL_027` artık yalnızca skor dışı Info/Interop precedence bildirimi olarak kalır; AGN/RTS enum kuralları bağımsızdır. |
| `P572bb984` | cemv_support | Yalnız tüm hizmetler cEMV kabul ediyorsa bildirilmeli *(soft)* | **KAPSAM DIŞI** | `XFL_028` yakınsıyor; "tüm hizmetler" koşulu ölçülmüyor. `P803cfa49` ile aynı koşul. 📌 **§'Yumuşak KISMİ'ler (22)' triyajında karara bağlandı; buraya YAZILMADIĞI için ayrıştırıcı KISMİ okumaya devam ediyordu — makine-okunur hâle getirildi.** |
| `P7917f3c5` | agency_id | `agency_id`/`route_id`/`trip_id` attribution'larından biri varsa diğerleri boş olmalı | **KANITLI** | `ATR_009` (Quality→**Spec**, #96 — *"the other ones must be empty"* normatif). |
| `Pebcbebf1` | is_producer | `is_producer`/`is_operator`/`is_authority`'den en az biri 1 olmalı *(soft)* | **KANITLI** | `ATR_003`. |
| `Pec6b6920` | headway_secs | Aynı sefer için birden çok headway tanımlanabilir ama **çakışamaz** | **KANITLI** | `FRQ_011` (Interop→**Spec**, #96 — *"must not overlap"* normatif). |
| `P257db6b1` | exact_times | `end_time`, son istenen sefer başlangıcından büyük olmalı | **KANITLI** → `FRQ_012` (`d4ac363e`). | |
| `P1ecc6733` | level_index | Zemin 0, üstü pozitif, altı negatif *(soft)* | **KAPSAM DIŞI** | `LVL_002` sayısal geçerliliği ölçer; zemin referansı feed dışı bilgi. Zemin referansı feed'den bilinemez; hangi katın "zemin" olduğu dışsal bilgidir. 📌 **§'Yumuşak KISMİ'ler (22)' triyajında karara bağlandı; buraya YAZILMADIĞI için ayrıştırıcı KISMİ okumaya devam ediyordu — makine-okunur hâle getirildi.** |
| `P24d95df2` | location_group_id | Üç kaynak genelinde benzersiz | **KANITLI** | `XFL_031` (hükmün üçüncü ucu; 1. turda `P042ba79f`/`P1afc582a`). |

## shapes.txt

| id | alan | hüküm | karar | dayanak |
|---|---|---|---|---|
| `P67d6bd72` | shape_pt_sequence | Artmalı, ardışık olmak zorunda değil | **KANITLI** | `SHP_004` + `SHP_008` (yinelenen). ✅ **İzin tarafı doğrulandı:** ardışık olmayan diziye ateşleyen kural yok — `stop_sequence` için yapılan aynı kontrol. |
| `P2a0dbcd7` | shape_dist_traveled | `shape_pt_sequence` ile artmalı, ters seyahat göstermemeli | **KANITLI** | `SHP_005` + `SHP_021` + `SHP_028`. |
| `Pdef3d025` | shape_dist_traveled | Birimler `stop_times.txt` ile tutarlı olmalı | KANITLI | ✅ **2026-12-04: KANITLI.** `STM_024` artık Spec kuralı ve iki dosyanın mesafesini aynı durak noktasında karşılaştırıyor (`distance_scale.rs`): birim tahmin edilmez, shape mesafesi cetveldir. Ölçüm: 52.518 shape, yanlış bulgu 0; km–mil, ayak, ×10 ve ×1000 karışımları bulunur. Sınır: karşılaştırılabilir shape'lerin ~%9'unda susar (çoğu `SHP_005`/`SHP_028`'in bildirdiği bozuk mesafe). |
| `P984ec73b` | shape_dist_traveled | Döngü/iç içe hatlarda önerilir *(soft)* | KISMİ | `SHP_017` komşu; döngü koşulu ölçülmüyor (`stop_times` tarafındaki `P7c96867d` ile aynı durum). |
| `Pd03c58da` | — | Duraklar shape'i tam kesmese de küçük mesafede olmalı *(soft)* | **KANITLI** | `SHP_012` · `SHP_014` · `GEO_009`. |
| `Pecd3617b` | — | Rota tabanlı hizmetler için `shapes.txt` bulunmalı, bölge tabanlı DRT için gerek yok *(soft)* | **KANITLI** | `RTS_017` (shape'siz hat) + `ARC_020`'nin DRT muafiyeti ([[project_arc020_drt_exemption]]) — istisna da doğru modellenmiş. |

## trips.txt

| id | alan | hüküm | karar | dayanak |
|---|---|---|---|---|
| `P03987db8` | shape_id | Rotada/stop_times'ta continuous pickup/drop-off varsa zorunlu | **KANITLI** | `TRP_019` (08-03'te Quality→**Spec**). |
| `P6f633bee` | trip_headsign | Araçta headsign gösteren tüm hizmetler için önerilir *(soft)* | **KANITLI** | `TRP_011`. |
| `Pfe2abba1` | trip_short_name | Verilmişse servis günü içinde benzersiz olmalı *(soft)* | KISMİ | `TRP_014` uzunluğu ölçer; servis günü içi benzersizlik ölçülmüyor. |
| `P98d7e2a2` | trip_short_name | Yolcular sefer adı kullanmıyorsa boş olmalı *(soft)* | **KAPSAM DIŞI** | `STP_022` ile aynı desen — "kullanılmıyorsa boş" feed'den bilinemez. |
| `Pfe1eb2fc` | direction_id | Yönlendirmede kullanılmamalı *(soft)* | **KAPSAM DIŞI** | Tüketiciyi bağlar. |
| `Pa2571719` | block_id | In-seat aktarma için `transfer_type=4` tercih edilmeli *(soft)* | **KAPSAM DIŞI** | Modelleme tercihi. `TRF_014`/`Pf8c9263a` komşu. |
| `P2c5055df` · `P7411f6b1` | — | Talep-üzerine bölüm hesaplaması; sapmalı-sabit hizmet *(soft)* | **KAPSAM DIŞI** | Tüketici hesaplaması. |

## feed_info.txt · calendar_dates.txt

| id | alan | hüküm | karar | dayanak |
|---|---|---|---|---|
| `P3e2e5c05` | feed_start_date | `feed_end_date`, `feed_start_date`'ten önce olamaz | **KANITLI** | `FIN_012` (Quality→**Spec**, #96 — *"must not precede"* normatif). |
| `Pc78e53ef` · `P3834f860` | feed_contact_email · feed_contact_url | En az biri sağlanmalı *(soft)* | **KANITLI** | `FIN_018`. |
| `P11f6523f` | feed_start_date | Bu dönem dışında da veri verilmesi önerilir *(soft)* | **KAPSAM DIŞI** | `FIN_016`/`FIN_017`/`CAL_014` komşu pencereleri ölçüyor (CAL_014 bu tavsiye gereği Bilgi). "dönem dışında da veri verilmesi" bir tavsiyedir; eksikliği feed'den ihlal olarak okunamaz. 📌 **§'Yumuşak KISMİ'ler (22)' triyajında karara bağlandı; buraya YAZILMADIĞI için ayrıştırıcı KISMİ okumaya devam ediyordu — makine-okunur hâle getirildi.** |
| `P637f73ea` | default_lang | Tüketici yolcunun dilini bilmiyorsa kullanılacak dil *(soft)* | **KANITLI** | `FIN_004` (geçerlilik). Cümle alan tanımı. |
| `P7cf5ea86` · `Pcbd2b455` · `Pa71d256d` | feed_lang | Çok dilli veride `mul` kullanılmalı ve çeviriler `translations.txt`'te olmalı; tek dilliyse `mul` kullanılmamalı *(soft)* | KISMİ ⚠️ | Aşağıda. |
| `Pd7cb6983` | — | `calendar_dates.txt` `calendar.txt` ile birlikte istisna tanımlamak için kullanılmalı *(soft)* | **KANITLI** | `ARC_008` (takvim çifti) + `CAL_006`/`CAL_018`. |

## dataset-publishing-general-practices (11, tamamı soft)

| id | tavsiye | karar | dayanak |
|---|---|---|---|
| `Pc6e7b067` · `Pa73d1591` | Kalıcı ve genel URL'de, zip adıyla yayınlanmalı | **KANITLI** | `ARC_028` — `k6_analytics.rs:3562`, sorgu dizesini ayıklayıp `.zip` uzantısını denetliyor. |
| `P308aa743` | Yayındaki veri en az 7 gün geçerli olmalı | **KANITLI** | `FIN_019` · `FIN_020` · `CAL_024` · `TRP_023`. |
| `P7a8ab180` | Süresi dolmuş takvimler kaldırılmalı | **KANITLI** | `CAL_013` · `CAL_009`. |
| `P5cb1a139` | Mümkünse 30 günü kapsamalı | KISMİ | 7 günlük eşik ölçülüyor, 30 günlük ayrı eşik yok. |
| `P0d80d05e` · `P99b3d7c3` | Login'siz indirilebilmeli; kapalı dağıtım istisnası | **KAPSAM DIŞI** | Barındırma politikası. (Açık issue #55 auth'lu feed'ler bu alanla ilgili.) |
| `P3f03b3f2` · `P194640d1` · `P1d4f536a` | Yinelemeli yayın; birleşik veri seti; 7 gün içindeki değişiklik `calendar_dates` ile | **KAPSAM DIŞI** | Yayın süreci; tek bir feed'den doğrulanamaz. |
| `Pc692d295` | `stop_id`/`route_id`/`agency_id` sürümler arası kalıcı olmalı | **KAPSAM DIŞI** | İki sürüm karşılaştırması gerekir — ürünün "karşılaştırma" özelliği bunu yapar ama kural değil. |
| `P65ebae47` | Web sunucu dosya değişiklik tarihini doğru bildirmeli | **KAPSAM DIŞI** | HTTP sunucu yapılandırması. |

## presence · term-definitions (9)

| id | içerik | karar |
|---|---|---|
| `P092897e2` · `P2f336837` · `Pf1ef25c1` · `Pb7cdf168` · `P3df40438` | `Required` / `Conditionally Required` / `Conditionally Forbidden` / `Recommended` tanımları | **META** — spec'in kendi terim sözlüğü. Bu tanımların **uygulaması** 302 hüküm atomudur ([[project_spec_conformance_2026_08]]); tanımın kendisi ölçülecek bir şey değil. |
| `P90cd23c4` | "Effective Fare Leg" tanımı | **META** |
| `Pa73d1591` | (yayın URL'si — yukarıda) | — |
| `P8bc2d625` · `Pd556e682` | TTS alanı üst alanla aynı bilgiyi taşımalı; kısaltmalar açılmalı *(soft)* | **KANITLI** — `STP_023` (`tts_stop_name` geçersiz). |

---

## Bulgu 14: `agency_phone` — spec'in açıkça izin verdiği biçimi reddediyoruz

Spec: *"Dialable text (for example, TriMet's **"503-238-RIDE"**) is permitted, but the field
must not contain any other descriptive text."*

`looks_like_phone` (`common.rs:227`) yalnız rakam ve `+ - ( ) . boşluk` kabul eder; **harf
içeren her değeri reddeder.** Spec'in kendi örneği (`503-238-RIDE`) bugün `AGN_007` ateşler.

⚠️ **Bu `PTH_017` sınıfı bir hata:** spec'in açıkça *permitted* dediği bir biçimi ihlal
sayıyoruz. Yönü önemli — geçerli veriyi yanlış işaretlemek, kaçırmaktan ağırdır.

Hafifletici: `AGN_007` **Quality** sınıfında (kontrol edildi), yani R1 yayın kapısını
etkilemiyor. Yine de yanlış pozitiftir ve ABD feed'lerinde vanity numaralar yaygındır.

**Yapılmadı:** düzeltme, "dialable text" ile "descriptive text" ayrımını gerektirir —
`503-238-RIDE` geçerli, `Call us at 503-238-1234 during business hours` değil. Sezgisel bir
kural (harf grupları telefon tuş takımına eşlenebiliyorsa ve ayrı kelime yoksa) yazılabilir.
Önce korpusta kaç feed'in etkilendiği ölçülmeli.

## Bulgu 15: `feed_lang = mul` — yanlış pozitif YOK, ama eşlik eden hüküm ölçülmüyor

Önce riskli olanı kontrol ettim: `mul` reddediliyor mu? **Hayır** — `looks_like_bcp47`
(`common.rs:216`) alt etiketlerin alfanumerik ve ≤8 karakter olmasını istiyor, `mul` geçiyor.
Yani `FIN_003` yanlış pozitif üretmiyor.

Ölçülmeyen kısım: spec `mul` kullanıldığında çevirilerin `translations.txt`'te bulunmasını
ister, ve tersine tek dilli veride `mul` kullanılmamasını. Bugün ikisi de sessiz.

Yumuşak (*should*) → Quality. Değeri orta: `mul` ilan edip çeviri koymayan bir feed,
tüketiciye adların dilini söyleyememiş olur.

---

## licenses.txt · transfers.txt — "Revised November 26, 2026" (2026-12-12, 5 yeni sert aday)

google/transit `3c9e7b904` → `9e5344c22` (#607 `licenses.txt` + SPDX ID tipi) ve gtfs.org'un
`min_transfer_time` satırını yenilemesi. Yeni yumuşak aday yok, düşen aday yok.

| id | alan | hüküm | karar | gerekçe |
|---|---|---|---|---|
| `Pfa11f687` | license_spdx_id | `custom_license_url` boşsa zorunlu | **KANITLI** | `LIC_001` (Spec): iki alan da boşsa. |
| `Pd94ef8f6` | license_spdx_id | Aksi hâlde yasak | **KANITLI** | `LIC_002` (Spec): iki alan da doluysa. |
| `Pd4dc0267` | custom_license_url | `license_spdx_id` boşsa zorunlu | **KANITLI** | `LIC_001`. |
| `P133d3933` | custom_license_url | Aksi hâlde yasak | **KANITLI** | `LIC_002`. |
| `Pe8d3c6bd` | min_transfer_time | `transfer_type=2` ise zorunlu | **KANITLI** | `TRF_005` (Spec); testi `transfer_type_2_without_min_transfer_time_produces_trf_005`. |

Modal taşımayan tip tanımı ("Valid SPDX ID values can be found in the SPDX License list") katalogda
görünmez; `LIC_007` (Spec, Orta) ölçer.

---

# 🔬 ÇAPA GRANÜLERLİĞİ — 50 satırın triyajı (2026-08-05)

Alan tablosu ekseninde çapa **alan** düzeyindedir, **atom** düzeyinde değil: bir alanda tek
bir Spec notice görülmesi, o alanın TÜM hüküm atomlarını "kapsanmış" sayar. Ölçüldü
(`anchor_granularity_report`): **302 atom / 192 alan**, ve **50 alanda** atom sayısı çapalayan
Spec kuralı sayısını aşıyor — hepsinde tam bir fark.

⚠️ **Aşmak "kanıtsız" demek değil:** tek kural iki atomu meşru olarak ölçebilir (`AGN_004` =
*"agency_timezone eksik veya geçersiz"* hem `presence` hem `format` bakar). Ayrım ancak
DAVRANIŞ test edilerek yapılır.

## Yöntem: grep değil, davranış

`grep is_empty()` **yanıltıcı çıktı** — yön söylemiyor ("boşsa atla" mı "boşsa raporla" mı).
`ARS_001` bunun kanıtı: grep `is_empty()` buldu, ama `areas.rs` `area_id`'yi yalnız okuyor.

Bunun yerine her şüpheli alan için **hedef alanı boş bırakan minimal bir feed** üretilip
doğrulayıcı koşuldu: `spec-audit/presence_probe.py`. `presence:required` atomu ancak boş
değerde bir notice çıkarsa gerçekten ölçülüyordur.

## Sonuç

| durum | alan | not |
|---|---|---|
| **MEŞRU** — tek kural iki atomu da ölçüyor | 37 | 6'sı örneklemle doğrulandı (`AGN_003`·`RTS_004`·`STM_005`·`TRP_001`·`CAL_003`·`SHP_002`), hepsi ateşledi |
| **TARİHSEL BOŞLUK** — 2026-08-05 snapshot'ı; güncel açık değil | **12** | aşağıda |
| **ATOM ÜRETİMİ KABA** | 1 | `RTS_018` — `continuous_drop_off` presence'ı `Conditionally Forbidden`; **boş değer ihlal DEĞİL**, atom eşleşmesi yanlış |

### Tarihsel kayıt — 12 eski boşluk (2026-08-05)

> **Güncel durum (2026-09-09):** Aşağıdaki tablo bu tarihteki audit snapshot'ıdır;
> güncel açık listesi değildir. Listedeki presence kontrolleri artık kodda ve rule
> registry'sinde temsil edilmektedir: `ARS_002`, `CAL_025`, `FMD_004`, `NET_004`,
> `RCT_008`, `XFL_032`, `XFL_033`, `XFL_034`, `SAR_003`, `SAR_004`, `TFR_008`,
> `TRP_035`. Bu kimlikler için kapanış yalnız registry varlığıyla değil, notice
> sahipliği ve test davranışıyla doğrulanır.
>
> Kural kimliği sayımı 12'dir; bazı eski özetlerde geçen “11” ifadesi bu listeyle
> uyumlu değildir ve kullanılmamalıdır. XFL ailesinde ayrıca header yokluğu ile boş
> değer ayrımı için runtime düzeltmesi izlenmektedir: sütun yoksa `ARC_025`, sütun
> mevcut ve değer boşsa ilgili XFL kuralı tek notice üretmelidir.

Bu bölüm tarihsel kanıt zincirini korur; güncel kararlar üstteki güncel durum tablosu
ve bu notla okunmalıdır.

### Alan boş bırakıldığında hiçbir kural konuşmuyordu

| alan | çapalayan kural | kuralın gerçekte ölçtüğü |
|---|---|---|
| `areas.area_id` | `ARS_001` | yalnız yinelenme (`areas.rs` 28 satır, boş kontrolü yok) |
| `calendar.monday`…`sunday` (7 alan) | `CAL_002` | yalnız geçersiz enum değeri; **boş gün alanı sessiz** |
| `fare_media.fare_media_id` | `FMD_001` | yalnız yinelenme |
| `networks.network_id` | `NET_001` | yalnız yinelenme |
| `rider_categories.rider_category_id` | `RCT_001` | yalnız yinelenme |
| `location_groups.location_group_id` | `XFL_031` | yalnız üç kaynak arası kimlik çakışması |
| `location_group_stops.location_group_id` | `XFL_022` | yalnız FK çözümü |
| `location_group_stops.stop_id` | `XFL_023` | yalnız FK çözümü |
| `stop_areas.area_id` | `SAR_001` | yalnız FK çözümü |
| `stop_areas.stop_id` | `SAR_002` | yalnız FK çözümü |
| `timeframes.service_id` | `TFR_002` | yalnız FK çözümü |
| `transfers.transfer_type` | `TRF_004` | yalnız geçersiz enum; boş sessiz (spec `Required`) |
| `trips.service_id` | `TRP_003` | yalnız FK çözümü |

**Desen çok net:** "X yineleniyor" ve "X bulunamadı" başlıklı kurallar **boş değeri hiç
görmüyor**. Yinelenme kontrolü boş anahtarları atlıyor (haklı olarak — boş değerler birbirinin
kopyası sayılmamalı), FK çözümü de boş değeri "referans yok" sayıp geçiyor. Aradaki hüküm —
*"bu alan zorunludur"* — ikisinin arasından düşüyor.

⚠️ **Bunların hiçbiri yanlış REDDETME üretmez** (yanlış negatif yönü), ama `presence:required`
302 atomun en kalabalık sınıfı ve bu 12'sinde iddia edilen kanıt gerçekte yok.

### Korpus ölçümü — 12 boşluk vahşi doğada ne kadar gerçekleşiyor

Üreteç: `spec-audit/presence_corpus.py` (239 feed). Sütun **varsa** ve değer **boşsa** sayılır;
sütunun hiç olmaması `ARC_025`'in alanıdır, bu boşlukların değil.

| alan | sütunu olan feed | boş satır | feed |
|---|---|---|---|
| `trips.service_id` | 236 | **24** | 5 |
| `calendar` 7 gün alanı | 210 | **6** (aynı satırlar) | 5 |
| `transfers.transfer_type` | 60 | 1 | 1 |
| `areas.area_id` | 13 | 0 | — |
| `location_groups.location_group_id` | 17 | 0 | — |
| `location_group_stops` (2 alan) | 6 | 0 | — |
| `networks.network_id` · `rider_categories.rider_category_id` | 2 | 0 | — |
| `fare_media.fare_media_id` · `stop_areas` (2) · `timeframes.service_id` | 1 | 0 | — |

**Gerçekleşen ihlal yalnız iki yerde:** `trips.service_id` (24 satır, 5 feed) ve `calendar`'ın
gün alanları (6 satır, 5 feed). Kalan dokuz alanın sıfır olması güçlü bir sonuç değil —
o dosyaları taşıyan feed sayısı zaten 1-17 arasında.

### 🔴 Bir boşluk daha eledi: `transfers.transfer_type`

Spec'in enum tanımı: *"**0 or empty** - Recommended transfer point between routes."* Boş değer
**açıkça geçerlidir**. Ama alan tablosu aynı alanı `presence=Required` işaretliyor — "Required"
burada sütunun bulunmasını anlatıyor, değerin dolu olmasını değil.

Yani `TRF_004`'ün boş değerde susması **doğru davranıştır** ve bu bir boşluk değildi.

**Aynı çelişki başka yerde var mı diye tarandı:** enum tanımında boşa izin veren 6 alan var,
beşi zaten `Conditionally Required/Forbidden` — yalnız `transfer_type` `Required` ile
çelişiyor. **Tekil bir vaka**, sistematik değil.

⚠️ Bu, atom üreticisinin bilinen bir körlüğü: `presence` sütununu okur, enum tanımının
metnini okumaz. Tek vaka olduğu için üreteç değiştirilmedi; burada kayıtlı.

### Rozet ekseni üzerindeki etki

Alan tablosu ekseninde dürüst ifade: **302 atomun 291'i davranışla kanıtlı, 11'i çapalı ama
ölçülmüyor.** (12'nin biri — `transfers.transfer_type` — spec'in kendi enum tanımı boşa izin
verdiği için boşluk değildi.) Önceki "302/302" çapaya dayanıyordu ve çapa bunları göremiyor.

**Ama 11'in yalnız 8'i vahşi doğada gerçekleşiyor** (`trips.service_id` + 7 calendar günü);
kalan 3 alan grubu için korpusta tek örnek yok ve o dosyaları taşıyan feed sayısı çok az.

---

## 📊 DURUM MAKİNESİ — kapanan hükümler (rozet hesabının girdisi)

Aşağıdaki eşleme `spec-audit/badge_status.py`'nin girdisidir; yüzde elle değil bundan
hesaplanır. Bir boşluk kurala dönüştüğünde satır BURAYA eklenir.

| aday | kural | commit |
|---|---|---|
| `Pd6bc0278` | `ARC_032` | `0ed19f93` |
| `Pd21dea02` | `PTH_029` | `509c5b54` |
| `P3af6af7b` · `Pb24eacd3` | `STP_044` | `509c5b54` |
| `P5f72fb5a` | `looks_like_url` düzeltmesi | `cfd8f7d4` |
| `P2c840d38` | `TRN_016` | `d4ac363e` |
| `P257db6b1` | `FRQ_012` | `d4ac363e` |
| `P71243b3e` · `P504bde32` | `STM_059` | `bb10592b` |
| `P9373b1fa` | `TRN_017` | `62571264` |
| `P5a5cced5` | `BKR_024` | `62571264` |
| `P2264440d` | `PTH_030` | `62571264` |

| ~~Pd84a0bcb (kimlik bilerek backtick'siz — kapalı SAYILMASIN)~~ | ~~`LOC_011`~~ | 🔴 **GERİ ALINDI 08-06** — `LOC_011` OpenGIS 6.1.11'in YALNIZ BİR KISMINI ölçüyor; kuralın kendi kartı dört maddeyi yanlış-negatif diye sayıyor (delik-delik kesişimi · deliğin kısmen dışarıda olması · ring yönü · iç kısmın bağlantılılığı). Hüküm **KISMİ**'dir, kapanmış değil. |
| `P38cd4e78` | `FPD_007` | `9beb1282` sonrası · 2026-09-11'de `FAR_013` listeden çıktı |
| `P612a9dbf` · `P0bb79a62` | `TRF_022` | 764 triyajı |
| `P9db18901` | `TRF_023` | 764 triyajı |
| `P5b7396a2` · `Pbd495b4e` | `PTH_031` | 506 turu |
| `Pa1fdaa0d` | `STM_060` | 2. dış denetim |

**KISMİ adjudikasyonu (5 sert):** ~~Pd84a0bcb→BOŞLUK~~ (**08-06'da GERİ ALINDI → KISMİ**, gerekçe aşağıda) · `P2c840d38`→BOŞLUK (kapandı) ·
`P257db6b1`→BOŞLUK (kapandı) · `P8681b6f4`→KAPSAM DIŞI · `P44a6984b`→KAPSAM DIŞI

**Kapatılan:** `Pd84a0bcb` → **`LOC_011`** (issue #67). Naif f64 ile kararsız olduğu ölçüldü
(aynı 21 poligonda 5↔17 arası sonuç); `robust` (Shewchuk adaptive-precision, bağımlılıksız,
`no_std`) eklendi ve gerçek sonuç **0 ihlal** çıktı — elle yazılsaydı 16 yanlış pozitif.

**Kapatılmayan sert boşluk: YOK.**

⚠️ `P38cd4e78` (ISO 4217 ondalık) bir süre "bilinçli yazılmayacak" diye kayıtlıydı; gerekçe
2.001.806 eşleşmenin ürünü boğacağıydı. **O gerekçe yanlıştı** ve sorgulanınca çöktü:
gürültü dosya-başına toplulama ile 38 notice'a iniyor (`DQ_016`/`ARC_032` deseni), yayın
riski ise severity ile — `Düşük·Spec`, R1 kapısı saf `Spec ∧ Kritik` olduğu için kuralı hiç
görmüyor. Karar ölçümle değil, **ölçümün yüzeysel okunmasıyla** verilmişti.

---

# ✅ KATALOG TAMAMLANDI — 273/273 → **299/299** (2026-08-06, iki düzeltmeyle)

> ⚠️ Bu bölümün 273 sayısı, İKİ case düzeltmesinden ÖNCEsidir. Katalog önce 279'a
> (büyük harf RFC 2119), sonra **299'a** (cümle başı modal + küçük harf yasak) çıktı;
> 26 yeni aday belgenin sonundaki **764 triyajı** ve **KALAN 506** bölümlerinde adjudike
> edildi. Aşağıdaki dağılım tarihsel kayıttır; güncel sayı `badge_status.py`'den okunur.

Aşağıdaki dağılım **sayıldı, tahmin edilmedi** — defterdeki her satırın karar etiketi
ile o satırdaki aday kimlikleri eşleştirilerek (`P` kimliği başına bir kez):

⚠️ **Bu dağılım 7. TURUN SONUNDAKİ hâldir (2026-08-03).** Sonrasında 27 KISMİ adjudike
edildi ve **her boşluk kapatıldı**; güncel dağılım için `badge_status.py`.

| karar | aday | oran |
|---|---|---|
| **KANITLI** — kural doğrudan ölçüyor | 155 | %57 |
| **KAPSAM DIŞI** — tüketiciyi bağlar / feed'den doğrulanamaz | 57 | %21 |
| KISMİ — komşu kural var, tam örtüşmüyor | 27 | %10 |
| **META** — tanım, örnek, rehber | 18 | %7 |
| **BOŞLUK** — hiçbir kural ölçmüyor | 11 | %4 |
| DOLAYLI — başka kurallarca yakalanıyor, adı konmamış | 4 | %1 |

⚠️ **11 boşluk ADAYI = 10 ayrı HÜKÜM.** Spec aynı tavsiyeyi birden çok cümleye bölüyor
(`platform_code` iki cümle, `feed_lang mul` üç cümle); aşağıdaki liste hükümleri sayar.

## Boşluklar — ölçüldü, HEPSİ KAPATILDI (durum: 2026-08-06)

Üreteç: `spec-audit/measure_gaps.py` (statik zip+csv taraması, doğrulayıcı koşulmaz).
Başlıklar `csv.reader` ile okunup normalize edilir — 08-02'de iki kez uydurma sonuç veren
tırnak/boşluk tuzağına karşı.

⚠️ **İlk yazımda bu tablo dokuz satırdı ve BİR BOŞLUĞU ATLIYORDU** (`pickup_type=2`
booking rule tavsiyesi, 2. turda bulgu olarak yazılmıştı ama özete girmemiş, dolayısıyla
issue de açılmamıştı). Doğru sayı **10 hüküm / 12 aday**.

| # | hüküm | sert | feed | bulgu | durum |
|---|---|---|---|---|---|
| 1 | Değerde **HTML etiketi** (`Pd6bc0278`) | ✅ | 4 | 1955 | ✅ **KAPANDI → `ARC_032`** (`0ed19f93`) |
| 2 | `traversal_time` tavsiyesi (`Pd21dea02`) | — | 4 | 24 | ✅ **KAPANDI → `PTH_029`** (`509c5b54`) |
| 3 | `platform_code` (`P3af6af7b`·`Pb24eacd3`) | — | 1 | 1 | ✅ **KAPANDI → `STP_044`** (`509c5b54`) |
| 4 | URL şeması (`P5f72fb5a`) | ✅ | 1 | 116 | ✅ **KAPANDI → `looks_like_url`** (`cfd8f7d4`) |
| 5 | ISO 4217 ondalık (`P38cd4e78`) | ✅ | 38 | 2.001.806 | ✅ **KAPANDI → `FPD_007`** (`708c2149`) — karar DEĞİŞTİ; 2026-09-11'de `FAR_013` kanıt listesinden çıkarıldı (`Bilgi·Quality`) |
| 6 | `record_sub_id` gereklilik yönü (`P9373b1fa`) | ✅ | **0** | 0 | ✅ **KAPANDI → `TRN_017`** (`62571264`) |
| 7 | `start_day`/`duration_max` (`P5a5cced5`) | ✅ | **0** | 0 | ✅ **KAPANDI → `BKR_024`** (`62571264`) |
| 8 | Boarding area + platform pathway (`P2264440d`) | ✅ | **0** | 0 | ✅ **KAPANDI → `PTH_030`** (`62571264`) |
| 9 | OpenGIS poligon geçerliliği (`Pd84a0bcb`) | ✅ | 5 | **0 ihlal** | ✅ **KAPANDI → `LOC_011`** (`9beb1282`, `robust`) |
| 10 | `pickup_type=2` booking rule (`P71243b3e`·`P504bde32`) | — | 1 | 4 | ✅ **KAPANDI → `STM_059`** (`bb10592b`, #69) |

**Ayrıca iki yanlış pozitif kapandı** (`50032512`): `AGN_007` artık vanity numarayı kabul
ediyor (spec'in kendi örneği), `STP_022`'nin kartı boş `stop_code`'un doğru olabileceğini
yazıyor. Hiçbir feed'in davranışı değişmedi.

### 10. boşluk: `STM_040` spec'in koşulunu ölçmüyor

Spec `pickup_booking_rule_id` için *"Recommended when `pickup_type=2`"* der (ve
`drop_off_type=2` için ikizini). `STM_040` ise **Flex penceresi** varken booking rule
eksikliğini ölçüyor (`k2/stop_times.rs:1571`). İkisi farklı popülasyon: `pickup_type=2`
("ajansı telefonla arayın") Flex penceresi olmadan da kullanılır.

Bu boşluk 2. turda bulgu olarak yazıldı ama özet tabloya girmedi ve issue açılmadı —
**tablonun kendisi bir kapsam kaybı yaşadı**, tam da bu defterin önlemek için var olduğu
şey. → **SONUÇ: ölçüldü ve `STM_059` yazıldı** (`bb10592b`). Predicate iki kez daraldı:
kapısız 97.355 satır → `booking_rules.txt` dosyası varsa 27 → kaydı varsa **4**.

### Ölçüm iki kararı değiştirdi

**HTML etiketi gerçek çıktı ve tahminimden büyük.** `mdb-1924` (Hong Kong) durak adlarında
`<BR>` taşıyor — 1176 durak: `[KMB+CTB] HIU TSUI STREET/<BR>HIU TSUI STREET, SIU SAI WAN ROAD`.
`mdb-3235` 774 daha. Bu adlar yolcuya gösteriliyor ve `<BR>` ham metin olarak görünüyor.
Spec'in *"must not contain HTML tags"* hükmünün tam hedefi.

**ISO 4217 için kural YAZILMAMALI.** İlk ölçümde `dec != want` kullandım → **2.001.806**
eşleşme, 38 feed. Sebep: `CZK 39` gibi ondalıksız tam sayılar korpusta evrensel ve tamamen
meşru okunuyor. Daraltıp yalnız **fazla** basamağı ölçtüm (`dec > want`) → 715 bulgu, 3 feed;
ama kalanların çoğu `HKD 0.0000` — biçimsel fazlalık, anlam kaybı yok. Değeri yok, gürültüsü
var.

### İki yanlış pozitifin ölçümü — bulgu 14 zayıfladı

`agency_phone`'da harf içeren değer korpusta **yalnız 2 feed'de** var ve ikisi de aynı
metni taşıyor: `80000078 (Liepājā); 80000079 (Pierīgā); 80700004 (…)`.

**Bu vanity numara DEĞİL** — spec'in *yasakladığı* "other descriptive text"tir. Yani
`AGN_007` bu iki feed'de **doğru** ateşliyor.

Spec'in örneklediği `503-238-RIDE` biçimi 239 feed'de **hiç geçmiyor.** Bulgu 14 teorik
olarak geçerli (izinli biçimi reddediyoruz) ama **pratikte hiçbir feed'i etkilemiyor.**
Düzeltmenin önceliği buna göre düşük; "dialable ↔ descriptive" ayrımını yazmak, ölçülen
hiçbir sorunu çözmez ve gerçek ihlalleri (yukarıdaki iki feed) kaçırma riski taşır.

⚠️ **Statik taramanın sınırı:** predicate'ler kural mantığını yaklaşık taklit eder ve
korpus 239 feed'dir — "0 bulgu" *"böyle veri yok"* değil, *"bu korpusta yok"* demektir.
`fare_leg_join_rules.txt` taşıyan feed'in olmaması gibi.

Ayrıca **iki yanlış pozitif** bulundu ve defterlendi: `agency_phone` vanity numaraları
(bulgu 14, `PTH_017` sınıfı) ve `STP_022`'nin spec'in açık iznine ters yönü (bulgu 5).
İkisi de Quality sınıfında olduğu için yayın kapısını etkilemiyor.

## 27 KISMİ adayın adjudikasyonu (2026-08-04)

"KISMİ" rozet iddiası için kullanılamaz — bir hüküm ya ölçülüyordur ya ölçülmüyordur.
Hepsi yeniden karara bağlandı.

### ⚠️ Önce bir çerçeve düzeltmesi: rozet paydası SERT hükümlerdir

Yumuşak hükümler (`should`, `recommended`) spec'in **zorunlu kılmadığı** şeylerdir. Onları
"karşılanmamış spec hükmü" saymak, `PTH_017`'nin hatasının defter düzeyinde tekrarıdır —
o kural bir tavsiyeyi norm diye dayatıyordu. Yumuşak hükümlerin karşılığı `Quality`
sınıfıdır ve **ayrı bir eksendir**: kapsanmaları iyidir, kapsanmamaları spec ihlali değildir.

Bu ayrım 27 adayı ikiye böler: **5 sert**, **22 yumuşak**.

### Sert KISMİ'ler (5) — rozet paydasını doğrudan etkiler

| id | hüküm | yeni karar | gerekçe |
|---|---|---|---|
| `Pd84a0bcb` | OpenGIS poligon geçerliliği | **BOŞLUK** | Zaten #67; KISMİ olarak da sayılıyordu → **çift sayım düzeltildi** |
| `P2c840d38` | `translations.field_value` alanın değeriyle **tam** eşleşmeli | **TARİHSEL BOŞLUK — KAPANDI → `TRN_016`** | O tarihte genel eşleşme doğrulaması yoktu; güncel kapsam ve kalan sınır üstteki translations tablosunda açıklanıyor. |
| `P257db6b1` | `exact_times=1` iken `end_time` son sefer başlangıcı ile başlangıç+`headway_secs` arasında olmalı | **TARİHSEL BOŞLUK — KAPANDI → `FRQ_012`** | O tarihte `FRQ_005` yalnız `end_time <= start_time`'ı ölçüyordu; güncel `FRQ_012` daha dar `exact_times=1` koşulunu ölçüyor. |
| `P8681b6f4` | `Text` tipi insan tarafından okunabilir olmalı | **KAPSAM DIŞI** | "İnsan okunabilir"in makine tanımı yok; `ARC_021` yaklaşıyor ama daha ileri gitmek yanlış pozitif üretir |
| `P44a6984b` | *"n-to-n continuations must respect both constraints"* | **KAPSAM DIŞI** | **Kaba cümle bölmenin artefaktı** — hükmün gövdesi önceki cümlelerde, bu cümle tek başına bir kısıt tanımlamıyor |

### Yumuşak KISMİ'ler (22) — ayrı eksen, rozet paydasında değil

| karar | adet | id'ler |
|---|---|---|
| **KANITLI** | 3 | `Pd0952f0f`·`Pd6d4d60e` (→`STM_050`) · `Pc29f644f` (→`FIN_013`, "fare_attributes.agency_id önerilen ama eksik") |
| **KAPSAM DIŞI** — koşul feed'den doğrulanamaz | 10 | `Peaccedd4`·`P07ae073c` ("ayrı zaman yoksa") · `P803cfa49`·`P572bb984` ("tüm hizmetler cEMV kabul ediyorsa") · `P6802b122` ("kısa tanım varsa") · `P130f8673` (e-posta doğrudan temas mı) · `P1ecc6733` (zemin referansı) · `P11f6523f` (dönem dışı veri) · `P43b15497` (ASCII tavsiyesi — `ARC_021` bilinçli daha geniş, [[project_recent_sessions]] VBB kararı) · `Pfe2abba1`'in "kullanılmıyorsa boş" kolu |
| **Quality boşluğu** — ölçülebilir ama ölçülmüyor | 9 | `P33d5b079` (Mixed Case yalnız `stop_id` scope'unda) · `P7c96867d`·`P984ec73b` (döngü koşulu) · `Pc45300d2` (headsign tüm sefer boyunca aynı) · `P2f98361b` (boarding area adı) · `Pfe2abba1` (servis günü içi benzersizlik) · `P7cf5ea86`·`Pcbd2b455`·`Pa71d256d` (`feed_lang=mul` ↔ `translations.txt`) · `P5cb1a139` (30 günlük kapsama; `FIN_020` 7 günü ölçüyor) |

Dokuz Quality boşluğu **kural adayıdır ama spec ihlali değildir**. Ayrı bir kuyruk;
issue açılmadı, çünkü hiçbiri ölçülmedi ve toplu değerleri düşük.

### Sert eksende net etki

```
önce : 12 boşluk adayı / 10 hüküm  (biri çift sayılmış)
sonra:  2 YENİ sert boşluk         (P2c840d38 · P257db6b1)
       -1 çift sayım               (Pd84a0bcb)
```

## Kataloğun kör noktası ÖLÇÜLDÜ (2026-08-03)

Defter baştan beri şunu yazıyordu: üreteç modal-tabanlıdır, *"All file and field names are
case-sensitive"* gibi modalsiz hükümleri **yapısal olarak kaçırır**, dolayısıyla 273 bir
**alt sınırdır**. Bu kör noktanın büyüklüğü artık tahmin değil.

Üreteç: `spec-audit/measure_modalless.py` — `extract_provisions.py`'ın ELEDİĞİ cümleleri
toplar ve normatif-olabilir sinyallere göre ayırır.

```
modal TAŞIYAN cümle (katalogda)   : 273
modal TAŞIMAYAN cümle             : 888
  ├─ normatif sinyal taşıyan      : 124
  │    ├─ betimleyici kalıp da var:  20   (düşük olasılık)
  │    └─ SAF ADAY                : 104
  └─ hiç sinyal yok               : 764   (büyük olasılıkla betimleyici)
```

### 104 saf adayın kategorileri — ve neden payda büyümüyor

| kategori | adet | değerlendirme |
|---|---|---|
| koşul / miras semantiği | ~45 | *"If this field is empty, the stop_time inherits any continuous pickup behavior…"* — tüketiciye **nasıl yorumlayacağını** söyler. İhlal edilemez, dolayısıyla ölçülemez. |
| öncelik / geçersiz kılma | 9 | *"This field overrides the default trips.trip_headsign…"* — aynı sınıf. |
| enum değer tanımı | ~13 | *"2 - cEMVs are not supported…"*, *"1 - Vehicle can accommodate at least one rider"* — değerin **anlamı**, hüküm değil. Geçerlilik zaten enum kurallarında. |
| tip tanımı | ~9 | *"Non-negative - Greater than or equal to 0."* — alan tablosu ekseninde `numeric` atomu olarak ölçülüyor. |
| bölüm başlığı | 14 | *"The following requirements apply to…"* — cümle değil, giriş. |
| **gerçek kısıt** | **3** | **üçü de kapsanıyor** ↓ |
| **case-sensitivity** | **1** | **kapsanıyor** ↓ |

### Dört gerçek modalsiz hüküm — hepsi zaten karşılanıyor

| hüküm | karşılık |
|---|---|
| *"Primary key (none) means that the file allows only one row"* (`feed_info`) | `FIN_015` — birden fazla `feed_info` kaydı |
| *"Each (`service_id`, `date`) pair may only appear once"* | `DQ_021` — `calendar_dates.txt` PK'sı `service_id`+`date` |
| *"A `route_id` can only be defined in one `network_id`"* | `k6_analytics.rs:4006` — *"bir hat yalnız bir ağa ait olabilir"* |
| *"All file and field names are case-sensitive"* | `KNOWN_FILES.contains(&raw_name)` tam eşleşmedir → `Agency.txt` tanınmaz, `agency.txt` eksik sayılır |

### Sonuç: payda anlamlı ölçüde büyümüyor

104 saf adayın içinde **henüz kapsanmamış tek bir ölçülebilir hüküm bulunamadı.** Modalsiz
kör nokta gerçekti ama **boş çıktı** — çünkü spec, bağlayıcı bir kısıt koyarken neredeyse her
zaman bir modal kullanıyor; modalsiz cümleler semantik, tanım ve rehberlik taşıyor.

⚠️ **Yöntemin sınırı:** 104 aday kategori örnekleriyle değerlendirildi, tek tek adjudike
edilmedi; 764 sinyalsiz cümleye hiç bakılmadı. Bu bir **alt sınır ölçümü**dür — "yeni hüküm
yok" değil, "aramanın bu turunda çıkmadı" demektir.

> 🔴 **BU BÖLÜMÜN SONUCU 2026-08-06'DA ÇÜRÜTÜLDÜ.** "Modalsiz kör nokta boş çıktı" cümlesi
> yanlıştı: 764 sinyalsiz cümlenin triyajı İKİ sistematik normatif kategori ve ÜÇ ölçülmeyen
> sert hüküm çıkardı. Bir sonraki bölüme bak.

---

# 🕳️ 764 SİNYALSİZ CÜMLENİN TRİYAJI (2026-08-06)

**Neden yapıldı:** yukarıdaki bölüm sinyal TAŞIYAN 104 cümleyi inceleyip "payda büyümüyor"
sonucuna varmıştı; sinyalsiz kalan 764'e hiç bakılmamıştı. %100 iddiasının paydasının
"alt sınır" olmasının sebebi buydu.

**Yöntem — tümünü okumak DEĞİL, kategori envanteri.** 764'ün tamamını okumak 7-8 oturum
sürerdi. Bunun yerine: deterministik 100 cümlelik örneklem oku → içindeki normatif
kategorileri BUL → her kategoriyi popülasyonda **tam** say. Örneklemin işi hüküm bulmak
değil, *hüküm taşıyan kategorileri* bulmaktır; kategori bulununca sayım artık örneklem
değil, tam sayımdır. İkinci bir 60'lık örneklem (yalnız sınıflanmamış 513'ten) yeni kategori
çıkmadığını doğruladı.

Üretim: `python3 spec-audit/measure_modalless.py spec.html --sample=100` (seed sabit).

## 100 cümlelik örneklemin dağılımı

| kategori | n | karar |
|---|---|---|
| Betimleyici (tanım/açıklama) | 60 | hüküm değil |
| Çıkarım gürültüsü (TOC, başlık, sayfa JS'i, parça) | 14 | ⚠️ aşağıya bak |
| Enum değeri listesi (`1 - Station .`) | 11 | **başka eksen** — alan tablosunun `enum-domain` atomu |
| **Birincil anahtar bildirimi** | 5 | 🔴 **gerçek hüküm, katalog dışı** |
| Presence parçası (`- Optional otherwise.`) | 2 | **başka eksen** — `presence` atomu |
| Tüketiciyi bağlayan | 1 | KAPSAM DIŞI |
| **BÜYÜK HARF modal taşıyan** | 2 | 🔴 **katalog hatası** |

Sert hüküm oranı ≈ %5-7. Ama bu oranın hemen tamamı **iki sistematik kategoriden** geliyor —
dağınık tek-tük hükümlerden değil. İkisi de aşağıda TAM sayıldı.

## 🔴 Kategori 1: BÜYÜK HARF RFC 2119 anahtarları — kataloğun kendi hatası

`extract_provisions.py`'nin `STRONG`/`SOFT` regex'leri `re.I` taşımıyordu ve `must`
küçük harfliydi. Spec ise `document-conventions` bölümünde anahtar kelimeleri **BÜYÜK
HARFLE** tanımlar ve `transfers.txt`'in sefer devamlılığı bölümü bunu bilfiil kullanır:

> The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL NOT", "SHOULD",
> "SHOULD NOT", "RECOMMENDED", "MAY", and "OPTIONAL" … are to be interpreted as
> described in RFC 2119.

Tam sayım: **9 cümle** (8'i `transfers.txt`, 1'i `document-conventions`). Katalog bunların
hiçbirini görmüyordu. Düzeltme: ayrı `UPPER_STRONG`/`UPPER_SOFT` regex'i (`re.I` DEĞİL —
`Required` presence etiketidir, `Must coordinate with driver` enum etiketidir; ikisi de
`re.I` ile yanlış pozitif olurdu). `MAY`/`OPTIONAL` bilinçli dışarıda: izin bildirirler.

Katalog **273 → 279**, kimlik kayması **0**.

| id | hüküm | karar | dayanak |
|---|---|---|---|
| `P6766c477` | RFC 2119 anahtar kelimeleri bu belgede RFC 2119'daki gibi yorumlanır | **META** | Spec'in kendi okuma talimatı; feed'de karşılığı yok. |
| `P430e47ab` | Birbirine bağlanan seferler AYNI ARAÇLA işletilmelidir | **KAPSAM DIŞI** | Gerçek dünya operasyonu; GTFS'te araç kimliği yok, feed'den doğrulanamaz. |
| `P612a9dbf` | 1-to-n devamlılıkta her `to_trip_id`'nin `service_id`'si ÖZDEŞ olmalı | ✅ **KANITLI** → `TRF_022` | Boşluktu; aynı turda kapatıldı. |
| `P9db18901` | n-to-1 devamlılıkta her `from_trip_id`'nin `service_id`'si ÖZDEŞ olmalı | ✅ **KANITLI** → `TRF_023` | Aynı. |
| `P0bb79a62` | Bir sefer birden çok devamlılığa girebilir, ama `service_id`'ler hiçbir hizmet gününde ÖRTÜŞMEMELİ | ✅ **KANITLI** → `TRF_022`+`TRF_023` | ⚠️ Bu hüküm diğer ikisini SINIRLAR; üçü tek predikatta birleşir (aşağı bak). |
| `Pb18edda4` | `from_trip_id`'nin son durağı `to_trip_id`'nin ilk durağına coğrafi olarak YAKIN OLMALI *(soft)* | BOŞLUK *(yumuşak eksen)* | Quality kuyruğuna. Eşik seçimi gerektirir; sert eksende değil. |

### ✅ KAPATILDI — `TRF_022` + `TRF_023` (aynı tur)

🔴 **ÜÇÜNCÜ HÜKÜM İLK İKİSİNİ SINIRLAR — harfiyen uygulamak YANLIŞ POZİTİF üretirdi.**
*"Hepsi özdeş olmalı"* kuralını düz yazsaydık, spec'in **açıkça izin verdiği** durumu
reddederdik: aynı sefer hafta içi A'ya, hafta sonu B'ye devam edebilir (iki ayrı devamlılık,
farklı `service_id`, çakışan gün yok). Bu tam olarak `PTH_017` hatasının biçimidir.

Veride bir satırın hangi devamlılığa ait olduğunu söyleyen alan **yoktur**; gruplama
örtüktür. Uygulanabilir tek okuma üç cümlenin BİLEŞİMİdir:

> ihlal = iki ortak seferin `service_id`'si **farklı** ∧ en az bir hizmet gününde **ikisi de aktif**

Bu predikat gerçek 1-to-n ayrımını (özdeş takvim) ve ayrı devamlılıkları (çakışmayan takvim)
sessiz bırakır, yalnız belirsiz kalanı bildirir. Üç negatif test `integration.rs`'te sabitlendi
— ikisi SUSMAYI kanıtlıyor, ki asıl risk oradaydı.

Sınıf **Spec**, severity **Yüksek** (`Kritik` DEĞİL): R1 yayın kapısı saf `Spec ∧ Kritik`'tir
ve belirsiz bir devamlılık feed'in geri kalanını kullanılamaz yapmaz.

🔎 **Yan bulgu — ESKİ bir hata çıktı:** `stop_areas.txt` eklenirken test düştü ve sebebi yeni
kod değildi. `DQ_021`'in bileşik anahtar emisyonlarının HEPSİ `entity_id=None` ile
yazılmıştı; dedup düzeyi `Entity` olduğu için anahtarları özdeşti ve keep-first hepsini teke
indiriyordu. Yani Fares v2 feed'inde hem `fare_leg_rules` hem `fare_transfer_rules`
yinelenmişse yalnız biri raporlanıyordu. `entity_id` artık dosya adıyla nitelenir.

## 🔴 Kategori 2: `Primary key ( … )` bildirimleri

Her dosya bölümü birincil anahtarını modalsiz bir satırla bildirir. Bu bir **benzersizlik
normudur** ama hiçbir modal taşımadığı için katalogda hiç yoktu. Tam sayım: **31 satır**
(30 dosya + 1 meta: *"Primary key (*) is used when all provided fields … are used to
uniquely identify a row"*). ⚠️ `fare_leg_join_rules.txt` **büyük K** ile yazıyor
(`Primary Key`) — kategori taramasının kendisi de bir kez case'e takıldı.

Kapsama denetimi (30 dosya, kural kural tarandı) — **27'si kapsanıyor**:
`AGN_010` · `STP_001` · `RTS_001` · `TRP_001` · `STM_032` · `CAL_001` · `FAR_001` ·
`RCT_001` · `FMD_001` · `FPD_001` · `ARS_001` · `NET_001` · `PTH_001` · `LVL_001` ·
`SHP_008` · `TRF_012`/`TRF_016` · `TRN_005` · `BKR_019` · `DQ_021` (route_networks,
attributions, fare_leg_rules, fare_leg_join_rules, fare_transfer_rules, location_groups,
location_group_stops) · `FRQ_011` · `TFR_005`. `feed_info.txt` = *Primary key (none)*, N/A.

**3 dosyada karşılık YOKTU → ✅ ÜÇÜ DE `DQ_021`'e EKLENDİ (aynı tur):**

| dosya | anahtar | neden önemli |
|---|---|---|
| `calendar_dates.txt` | (`service_id`, `date`) | Aynı gün için iki kayıt → biri `exception_type=1`, diğeri `2` olabilir; hangisinin kazandığı tanımsız. Bu, servis gününü sessizce değiştirir. ⚠️ Dosya STREAM edilir, kayıt Vec'i yoktur; K2 indeksinin `added`/`removed` listeleri sıralıdır ve dedup uygulanmaz → yinelenme orada hâlâ görünür. Notice **servis başına** toplanır (Entur'da tarih başına notice patlardı). |
| `stop_areas.txt` | (`*`) | Tam satır tekrarı. `SAR_001..004` yalnız FK ve boşluk ölçüyor. |
| `fare_rules.txt` | (`*`) | Tam satır tekrarı; ücret eşleşmesinde çift sayım. |

⚠️ Bunlar **benzersizlik ekseni**dir, düzyazı rozetinin paydasında değildirler — `Primary key`
satırları modal taşımadığı için katalogda hüküm olarak durmuyorlar. Rozet yüzdesi bu üç
kuraldan etkilenmez; eksikliği görünür kılan şey triyajın kendisiydi.

⚠️ `FRQ_011`/`TFR_005` anahtarı DOĞRUDAN ölçmez, **çakışma** ölçer — özdeş satırlar zaten
çakışır, o yüzden kapsanmış sayılır. Ama geçersiz `start_time`/`end_time` taşıyan yinelenmiş
satırlar ikisinin de dışında kalır. [Olası] dar bir kalıntı; şimdilik açılmıyor.

✅ **Yan doğrulama:** spec *"New headways may start at the exact time the previous headway
ends"* der; `FRQ_011` karşılaştırması `cur_start < max_end` (KATI) — izne birebir uyuyor.

## Yöntemsel çıktı

🔴 **`re.I` yokluğu üç kez ısırdı, ikisi bu turda:** `STRONG`/`SOFT` büyük harf RFC 2119'u
(9 cümle, 3'ü ölçülmeyen sert hüküm), kategori taramam `Primary Key`'i, `SIGNALS` ise cümle
başındaki `Matches`/`Same as`'i kaçırdı. **Spec metnine regex uygularken case varsayımını
YAZ ve GEREKÇELENDİR** — burada `re.I` eklemek de yanlış olurdu (`Required` bir etikettir),
doğrusu ayrı büyük-harf regex'i.

🔴 **Örneklem "hüküm" değil "kategori" arar.** 100 cümlede 5 birincil-anahtar satırı görmek
"5 hüküm buldum" değil, "birincil anahtar bildirimleri normatif ve katalog dışı" demektir;
sonrasında sayım tam yapılır (31). Tek tek okumaya göre ~8 kat ucuz ve daha güvenilir.

⚠️ **Çıkarım gürültüsü %14** — `attributions.txt` bölümünün "düzyazısı" sayfanın çerez
onay JS'ini içeriyor (`__md_get`, Cloudflare challenge betiği). Zararsız (hiçbir modal
taşımıyor) ama `prose_of()`'un `<script>` etiketlerini ayıklamadığını gösteriyor.

---

# 📖 KALAN 506'NIN TAMAMI OKUNDU (2026-08-06, aynı gün)

Yukarıdaki tur örneklemle kategori aramıştı ve *"artakalan betimleyici görünüyor"* demişti.
Kullanıcı kalanı okumamı istedi. **İyi ki istedi: örneklemin bulamadığı ÜÇÜNCÜ bir case
kaçağı çıktı ve 20 cümle daha katalog dışındaydı.**

Üretim: `python3 spec-audit/measure_modalless.py spec.html --residual` (yapısal kategoriler
artık betiğin içinde, `STRUCTURAL` sözlüğü → kalan yeniden üretilebilir).

## 🔴 Üçüncü case kaçağı — cümle BAŞI modal + küçük harf yasak

Katalog cümle ORTASINDAKİ küçük harfli modalı ve TAMAMI BÜYÜK biçimi arıyordu. Spec ise
alan açıklamalarını sık sık **modalla başlatıyor** (özne bir önceki cümlededir) ve yasağı
bazen **küçük harfle** yazıyor:

| kaçak biçimi | n | örnek |
|---|---|---|
| cümle başı `Must`/`Shall` | 8 | *"Must be unique in areas.txt."* |
| küçük harf `is/are forbidden` | 6 | *"Values greater than 24:00:00 are forbidden."* |
| cümle başı `Should` | 4 | *"Should not be a duplicate of stop_name."* |
| fiil çekimi `requires` | 2 | *"…requires two records in stop_times.txt…"* |

Düzeltme: `LEAD_STRONG`/`LEAD_SOFT`. **`re.I` yine EKLENMEDİ** — `Required`/`Forbidden`
presence etiketidir, `re.I` sıradan düzyazıyı hüküm sayardı. Katalog **279 → 299**, kimlik
kayması **0**.

⚠️ `^(Must|Shall)` enum etiketiyle çakışmıyor: enum satırları `"3 - Must coordinate…"`
biçiminde başlıyor. Sekiz eşleşmenin sekizi de gerçek hüküm çıktı — desen ölçülerek daraltıldı.

## 20 yeni adayın adjudikasyonu

| id | hüküm | karar | dayanak |
|---|---|---|---|
| `P91ff9ba5` | `areas.area_id` benzersiz olmalı | **KANITLI** | `ARS_001` |
| `Pedaac477` | `networks.network_id` benzersiz olmalı | **KANITLI** | `NET_001` |
| `P05d556b5` | `pathways.pathway_id` veri setinde benzersiz olmalı | **KANITLI** | `PTH_001` |
| `Pc1ed2281` · `Pb194db96` | pathway uç noktası peron/giriş/düğüm/biniş alanı olmalı | **KANITLI** | `PTH_026` |
| `P3db455d6` | `stop_times.shape_dist_traveled` shapes ile aynı birimde olmalı | KANITLI | ✅ **2026-12-04: KANITLI.** `STM_024` artık Spec kuralı ve iki dosyanın mesafesini aynı durak noktasında karşılaştırıyor (`distance_scale.rs`): birim tahmin edilmez, shape mesafesi cetveldir. Ölçüm: 52.518 shape, yanlış bulgu 0; km–mil, ayak, ×10 ve ×1000 karışımları bulunur. Sınır: karşılaştırılabilir shape'lerin ~%9'unda susar (çoğu `SHP_005`/`SHP_028`'in bildirdiği bozuk mesafe). |
| `Peb36dead` · `P28c5b709` | `timeframes` start/end_time > 24:00:00 yasak | **KANITLI** | `TFR_006` |
| `P770d4d86` | `duration_limit` tam saniye tam sayısı olmalı | **KANITLI** | `FTR_006` |
| `P2f291c33` | `locations.geojson` geometrisi Polygon/MultiPolygon olmalı | **KANITLI** | `LOC_002` (Kritik·Spec) — `k1_parse.rs:1879`. #96'da kural adı yazıldı: satır yalnız dosya adı veriyordu, kanıt makine-okunur DEĞİLDİ. |
| `Pfe619a22` | `stop_desc`, `stop_name`'in kopyası olmamalı *(soft)* | **KANITLI** | `STP_031` |
| `P72501068` | `route_desc`, route adlarının kopyası olmamalı *(soft)* | **KANITLI** | `RTS_023` |
| `Pa6690298` | `route_url`, `agency_url`'den farklı olmalı *(soft)* | **KANITLI** | `RTS_020` |
| `P5b7396a2` · `Pbd495b4e` | uç nokta `stop_access=1` olan durak olamaz | **KANITLI** → `PTH_031` (`506` triyajı). | |
| `P7ae1fa9d` | `agency_lang` sağlanmalı *(soft)* | **KAPSAM DIŞI** | 2026-09-11'de Quality kuyruğundan ÇIKARILDI, gerekçe aşağıda ("Bulgu 14"). Geçerlilik `AGN_006`, tutarlılık `AGN_013`/`AGN_017` ile ölçülüyor; VARLIK tavsiyesi bilinçli ölçülmüyor. |
| `Pa1fdaa0d` | geojson geometri + pencere + pickup/drop_off eşzamanlı örtüşmesi yasak | **KANITLI** → `STM_060` (2. dış denetim). | Önceki mimari gerekçe geçersizdi; geometri ve pencere girdileri artık K4'te birlikte ölçülüyor. |
| `P1ced9134` | aynı bölge içi seyahat İKİ `stop_times` kaydı gerektirir | **KAPSAM DIŞI** | **Modelleme talimatı, ihlal predikatı değil.** Tek kayıt geçerlidir (bölgede binip başka durakta inmek meşru); "üretici bölge-içi seyahat kastetti" bilgisi veride yok. Dejenere hâl (tek duraklı sefer) `STM_033`'te. |
| `Pcb0bc0b7` | *"2 - Transfer requires a minimum amount of time…"* | **META** | `transfer_type` enum değerinin tanımı; yükümlülük `min_transfer_time`'da (`TRF_001/002`). |
| `P7413e90c` | *"For examples that demonstrate what is forbidden, see the data example page."* | **META** | İşaret cümlesi; `forbidden` kelimesi içerdiği için aday oldu. |

### 🔴 `PTH_031` — bir spec cümlesinin ikinci kolu yıllardır ölçülmüyordu

Spec tek cümlede iki şey yasaklar: *"Values for stop_id that identify stations
(`location_type=1`), **or stops with `stop_access=1`**, are forbidden."* Birinci kol
`PTH_026`'ydı. İkinci kolun yerinde **"o ayrı bir olgudur ve burada KAPSAM DIŞIDIR" diyen
bir kod yorumu** duruyordu — ama hükmü ölçen başka kural da yoktu. `STP_027` TERS olguyu
ölçüyor (pathway'li istasyonda `stop_access` BOŞ bırakılmış peron), yani "doldurun" diyor;
buradaki hüküm "dolu ve 1 ise pathway olamaz" diyor. Aynı alan, zıt yön.

⚠️ **DERS: "kapsam dışı" diyen bir kod yorumu, kararın VERİLDİĞİNİ gösterir, hükmün
KARŞILANDIĞINI değil.** Defterle bağlanmamış her muafiyet böyle sessizce kaybolur —
`AGN_001` ölü kuralının ve `⚠️ GERİLİM` etiketinin aynı ailesi.

## Rozet üzerindeki etki (506 turu)

Sert eksende payda **134 → 146** (16 yeni sert hükmün 2'si META, 2'si KAPSAM DIŞI), pay da
**+12** (10'u zaten kanıtlıydı, 2'si `PTH_031` ile kapandı) → **146/146 = %100** korunuyor.
Yumuşak eksende payda 65 → 69, pay 42 → 45; bir yeni yumuşak boşluk (`agency_lang` varlık
tavsiyesi). ⚠️ Sayı `badge_status.py`'den okunur; buradaki rakam kayıt amaçlıdır.

⚠️ **Bu turun asıl çıktısı yüzde değil:** iki tur üst üste payda hatası çıktı. Sayının
kendisi sağlam, **paydanın nasıl kurulduğu** hâlâ iddianın zayıf noktası.

## Rozet üzerindeki etki

Sert eksende payda **+3** (5 yeni sert hükmün 1'i META, 1'i KAPSAM DIŞI), pay ilk anda **+0**
→ düzyazı ekseni **%100 → %97,8 (131/134)**. Bu bir gerileme değildi, **paydanın
düzeltilmesiydi**: üç hüküm zaten ölçülmüyordu, yalnız görünür oldular.

Aynı turda üçü de kurala dönüştü (`TRF_022`/`TRF_023`) → **134/134 = %100**, bu kez payda
doğru. ⚠️ Sayı yine `badge_status.py`'den okunur. **Ve aynı gün bir kez daha büyüdü**:
506 kalıntının okunması üçüncü bir case kaçağı çıkardı, payda 146'ya taşındı (aşağıdaki
"KALAN 506" bölümü).

## ⚠️ Bu sayı ne demek DEĞİL

**"Spec'in %54'ünü karşılıyoruz" DENEMEZ.** Payda bu kataloğun kendi kapsamıdır ve
üç sınırı vardır:

1. **Modal taşımayan hükümler görünmez.** *"All file and field names are case-sensitive"*
   bağlayıcıdır ama `must`/`shall` içermediği için katalogda yok. 279 bir **alt sınırdır**.
   ✅ **2026-08-06'da ÖLÇÜLDÜ ve alt sınır bir kez daraltıldı:** modalsiz 764 cümlenin
   triyajı iki sistematik kategori çıkardı — büyük harf RFC 2119 (katalog hatasıydı,
   düzeltildi) ve `Primary key ( … )` bildirimleri (benzersizlik ekseni; 31'in 28'i
   kapsanıyor). Sınır KALKMADI, ama artık "hiç bakılmadı" değil "iki kategori tarandı".
2. **Kaba cümle bölme.** Bir cümle birden çok hüküm taşıyabilir (`P44a6984b` örneği), ve
   bazı adayların bağlamı önceki cümlelerdedir. Ek olarak çıkarım ~**%14 gürültü** taşır
   (TOC satırları, `¶` başlıkları, sayfanın çerez-onay JavaScript'i).
3. **KAPSAM DIŞI %23'tür ve bu doğrudur** — spec tüketici davranışını da `must` ile yazar.
   Bir doğrulayıcının bunları ölçmemesi eksiklik değil, tanım gereğidir.

Dürüst cümle şudur: **spec'in alan tablosundan çıkan 302 hüküm atomunun 300'ü çapalı;
düzyazı ekseninde 299 adaydan feed'den doğrulanabilir 147 sert hükmün **145'i**
ölçülüyor (%98,6).** Payda 2026-08-06'da bir kez düzeltildi (büyük harf RFC 2119) — sayının
kendisi değil, **paydanın nasıl kurulduğu** iddianın zayıf noktasıdır.

~~Açık kalemler~~ → **9 BOŞLUĞUN HEPSİ KAPANDI.** URL şeması (`cfd8f7d4`) · HTML etiketi
(`ARC_032`) · OpenGIS poligon (`LOC_011`) · `pickup_type=2` (`STM_059`) · `platform_code`
(`STP_044`) · `traversal_time` (`PTH_029`) · boarding area/platform pathway (`PTH_030`).

**764 triyajı (2026-08-06) üç yeni sert boşluk açtı ve ÜÇÜ DE AYNI TURDA KAPANDI:**
`P612a9dbf` · `P0bb79a62` → **`TRF_022`** · `P9db18901` → **`TRF_023`**.
Düzyazı ekseninin DIŞINDA, benzersizlik ekseninde üç dosyanın birincil anahtarı
ölçülmüyordu → **`DQ_021`** genişletildi (`calendar_dates.txt` · `stop_areas.txt` ·
`fare_rules.txt`).

⏳ **Açık kalan tek kalem yumuşak:** `Pb18edda4` — *"son durak ilk durağa coğrafi olarak
YAKIN olmalı"* (soft). Eşik seçimi gerektirir, Quality kuyruğunda.

## ⏳ Notices hükmü — katalog yenilenince karar satırı olacak (2026-12-18, issue #205)

> *"Notices must not replace or duplicate machine-readable information that is already modeled
> (or meant to be modeled) in existing GTFS files."* — `notices.txt`, MobilityData/gtfs PR 638

**Karar: KAPSAM DIŞI, kural yazılmaz.** Hüküm normatiftir ama ihlali yalnız serbest metnin
anlamından çıkar; kelimeye bakan bir kural geçerli notları işaretler. gtfs.org sayfası Notices'ı
henüz yayınlamadığı için hükmün katalogda kimliği yok ve yüzdeye girmez. `extract_provisions.py`
onu ürettiğinde bu bölüm, o kimlikle bir karar satırına çevrilir.
