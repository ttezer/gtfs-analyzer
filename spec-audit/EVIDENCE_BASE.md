# Kanıt tabanı — "GTFS Spec uygunluğu" iddiası neye dayanıyor

> **Bu belge iddiayı savunmaz, DENETLENEBİLİR kılar.** Her satırın karşısında ölçümün
> nasıl yeniden üretileceği yazılıdır. Bir iddiayı çürütmek isteyen okuyucu için
> "Bu iddiayı ne çürütür" bölümleri konmuştur.
>
> Durum: **2026-08-11** · kural sayısı **595** (38 grup)
>
> ⚠️ **Buradaki hiçbir sayı elle güncellenmez ve belge bir commit'e SABİTLENMEZ.** Önceki
> sürüm `origin/main = 62fa86b9` yazıyordu ve dört commit sonra hâlâ öyle duruyordu — dış
> denetim bunu "mevcut durum kanıtı gibi okunuyor ama eski bir durumu gösteriyor" diye
> yakaladı. Güncel rakam için **`python3 spec-audit/badge_status.py`** çalıştırın; CI'da da
> kapı olarak koşuyor.

---

## 0. Önce sınır: bu belge NE İDDİA ETMİYOR

1. **"GTFS spec'inin %100'ünü karşılıyoruz" DENMİYOR.** Ölçülen şey, iki makine-okunur
   **kataloğun kendi kapsamıdır**. Katalog spec'in kendisi değildir.
2. **Yumuşak (`should`/`recommended`) hükümler kasıtlı olarak %100 DEĞİL** (%65,2). Bir
   tavsiyeyi norm saymak geçerli feed'i reddeder; bu proje o hatayı bir kez yaptı
   (`PTH_017`) ve bir daha yapmamak için yumuşak ekseni ayrı tutuyor.
3. **Korpus 242 feed'dir, evren değildir.** "Yanlış pozitif ölçülmedi" ≠ "yanlış pozitif yok".
4. **Tüketici tarafını bağlayan hükümler ölçülmez** — 190 sert hükmün **28'i KAPSAM DIŞI**,
   14'ü META; ikisi paydadan düşer (190 − 42 = 148). 🔎 **#96 (2026-08-09): bu iki sayı 24/13'ten
   büyüdü.** Kanıt-sınıfı denetimi beş hükmün öznesinin feed DEĞİL tüketici/yolcu olduğunu ortaya
   çıkardı: üç `cemv_support` öncelik cümlesi (*"shall take precedence"* — çelişkiyi öngörür ve
   çözer, yasaklamaz), `transfer_type=5`'in enum tanımı (META) ve *"yolcu inip yeniden binmeli"*
   (özne yolcu). Beşi de kanıtlı sayılıyordu. Bir doğrulayıcının bunları ölçmemesi
   eksiklik değil, tanım gereğidir.

---

## 1. İki eksen ve bugünkü değerleri

| eksen | değer | ne demek |
|---|---|---|
| **Düzyazı hükümleri** | **148 / 148** | Spec metnindeki normatif cümlelerden feed'den doğrulanabilir olanlar |
| **Alan tablosu atomları** | **304 / 304 ÇAPALI** | Her geçerli atomda EN AZ BİR Spec notice çapası var — **semantik tamlık DEĞİL** (§5.4) |
| Yumuşak hükümler | 45 / 69 (%65,2) | **Hedef değil** — Quality sinyali |

`P1d9a0191` artık **KANITLI** sayılır: `RCT_006`, birden fazla uygun kategoriye
sahip `fare_product_id` için default kategori sayısının tam olarak bir olmasını
denetler; hem hiç default olmamasını hem de birden fazla default olmasını raporlar.
`P79f202e6` aynı kuralın `fare_products.rider_category_id` üzerinden uygunluk
kümesini kuran tarafını kanıtlamaya devam eder.

🔴 **Düzyazı ekseni 2026-08-06'da BAĞIMSIZ DENETİMDE %100'den düştü.** Denetim iki hata
buldu ve ikisi de kabul edildi:
- `Pa1fdaa0d` (geojson/pencere/pickup eşzamanlı örtüşmesi) **KAPSAM DIŞI değil BOŞLUK'tu.**
  Gerekçemiz *"poligon geometrisi saklanmıyor"*du — bu bir **mimari eksik**, doğrulanamazlık
  değil. Payda 146 → **147**. ✅ **2026-08-07'de KAPATILDI (`STM_060`):** geometri artık
  K1 → K4 taşınıyor. ⚠️ İlk uygulama gerçek veride **21 yanlış pozitif** üretti (aynı
  `location_id`'li iki kaydı ihlal sayıyordu, oysa spec bölge-içi seyahat için onu ZORUNLU
  kılıyor ve MD aynı kuralı uyguladığı hâlde susuyor) → aynı-bölge çifti muaf, korpusta 0.
- `Pd84a0bcb` (OpenGIS 6.1.11 geçerliliği) **KANITLI değil KISMİ'dir.** `LOC_011` hükmün bir
  kısmını ölçüyor; kuralın KENDİ KARTI dört maddeyi yanlış-negatif diye sayıyor (delik-delik
  kesişimi · deliğin kısmen dışarıda olması · ring yönü · iç kısmın bağlantılılığı).
  Pay 146 → **145**. ✅ **2026-08-07'de KAPATILDI (issue #74) → KANITLI, pay 147.** Üç madde
  08-06/07'de, madde 5 (iç kısmın bağlantılılığı) 08-07'de kapandı: ölçüt "iki ring iki
  noktada dokunuyor" özel hâlinden **ring temas grafiğinde çevrim**e çevrildi, ring'in
  kendine teması öz-döngü olarak eklendi. ⚠️ **Ring yönü listeden ÇIKARILDI, ölçülmüyor:**
  6.1.11 yönelim şart koşmaz (o kural RFC 7946 §3.1.6'nın serileştirme kuralıdır), ölçmek
  `PTH_017` hatasını tekrarlardı. ⚠️ İlk uygulama gerçek veride **3 feed'de yanlış pozitif**
  üretti (aynı koordinat ardışık ÜÇ kez yazılıyordu) → ring ardışık yinelemelerden
  arındırılıyor; `locations.geojson` taşıyan 6 feed'in tamamında bulgu farkı **0**.

🔴 **2026-08-07: EKSEN %100'DEN YİNE DÜŞTÜ — bu kez bir FALSIFIER yüzünden.**
`Pfedb83cf` ve `Pa4c60372` (*"tırnak/virgül içeren değerler tırnak içine alınmalı"*,
*"her tırnak bir tırnakla kaçırılmalı"*) `ARC_013` üzerinden **DOLAYLI** sayılıyordu.
Dış okuma tokenizer'ı açtı: tırnaksız alan dalı yalnız `,`/LF/CR'de duruyor, `"` sıradan
karakter sayılıyordu. **Ölçüldü:** ihlalli feed'in bulgu kümesi geçerli feed'inkiyle
BİREBİR aynı çıktı — hüküm ölçülmüyordu, ölçülüyor SANILIYORDU.
- `Pa4c60372` → **KANITLI** (`ARC_033`, yeni kural)
- `Pfedb83cf` → **KISMİ**: tırnak yarısı ölçülüyor, **virgül yarısı yapısal olarak
  saptanamaz** (tırnaksız virgül fazladan sütun üretir; `ARC_012` bunu bildirir ama sebebini
  söyleyemez). Pay 147 → **146**.
  → 2026-12-04: **KANITLI** (`ARC_012`, `ARC_033`); gerekçe ve sınır `PROVISION_TRIAGE.md` satırında

🔴 **AYNI GÜN PAYDA DA BÜYÜDÜ (147 → 148, issue #81).** *"All file and field names are
case-sensitive."* cümlesi katalogda **hiç yoktu**: modal taşımıyor, tarama ise
modal-güdümlü. Katalogda olmayan bir hüküm adjudike de edilemez, ÖKSÜZ de sayılamaz —
yani "147/147" bilinen sert düzyazı hükümlerinin tamamı hakkında bir cümle DEĞİLDİ.
Cümle artık katalogda (`P71943a6f`) ve **KANITLI**: yanlış-case dosya adı zorunlu dosya
sayılmıyor (Fatal), yanlış-case zorunlu sütun `ARC_025` üretiyor. İkisi de ölçüldü.

⚠️ **Yüzdenin düşmesi bu belgenin çalıştığının işaretidir.** "Bu iddiayı ne çürütür"
bölümleri tam bunun için var; çürüten okuma geldi ve sayı düzeldi.

⚠️ **İki eksen ÖRTÜŞÜR, TOPLANMAZ.** Aynı hüküm hem düzyazıda hem alan tablosunda
görünebilir. "446 hüküm karşılanıyor" gibi bir toplam **yanlıştır**.

**Yeniden üretim:**
```
python3 spec-audit/badge_status.py                 # düzyazı ekseni
cargo test -- --ignored anchor_granularity_report --nocapture   # alan tablosu ekseni
```
Yüzde elle yazılmaz; `badge_status.py` `PROVISION_TRIAGE.md`'yi okuyup hesaplar.
Adjudike edilmemiş hüküm varsa **çıkış kodu 1** döner — CI'da kapı olarak kullanılabilir.
⚠️ 2026-08-06 denetimine kadar bu yalnız EKRANA BASILAN BİR UYARIYDI ve betik `return 0`
ile başarıyla çıkıyordu; yani "geçersiz sayar" ifadesi insan yorumuna bağlıydı, kapı değildi.

### Bu iddiayı ne çürütür
- `badge_status.py` "ADJUDİKE EDİLMEMİŞ N HÜKÜM" satırı basıyorsa yüzde eksik paydadır.
- Kataloğun kendisi eksikse yüzde anlamsızdır → **bölüm 2**.

---

## 2. Paydanın güvenilirliği — iddianın EN ZAYIF halkası

Düzyazı kataloğu spec metnini modal kelimelerle tarar. **Payda 2026-08-06'da İKİ KEZ
düzeldi ve iki düzeltmenin ikisi de aynı sınıf hataydı: case varsayımı.**

| tur | ne kaçmıştı | katalog | sonuç |
|---|---|---|---|
| başlangıç | — | 273 | %100 (131/131) |
| 1. düzeltme | BÜYÜK HARF RFC 2119 (`MUST`) — 9 cümle | 279 | %97,8 → `TRF_022`/`TRF_023` ile %100 |
| 2. düzeltme | cümle başı `Must`/`Should` + küçük harf `are forbidden` + `requires` — 20 cümle | **299** | %98,6 → `PTH_031` ile **%100** |

**Aynı gün iki kez yanılmış bir ölçüm aracının üçüncü kez yanılmayacağının kanıtı yoktur.**
Bugün yapılan şey, kaçağın *kaynağını* kurutmaktı: **modal taşımayan cümlelerin tamamı
okundu.** Düzeltmelerden sonra bugünkü sayım: 862 modalsiz cümle (124'ü normatif sinyal
taşıyor, 738'i sinyalsiz); sinyalsizlerin 252'si yapısal kategori (enum değeri, TOC
başlığı, örnek, presence parçası, `Primary key` bildirimi, sayfa JS'i), kalan **506'sı tek
tek okundu**. Artık "bakılmamış cümle" yok.

Kalan yapısal zayıflıklar — kapatılmadı, **kayıt altına alındı**:
- Cümle bölme kaba: bir cümle birden çok hüküm taşıyabilir.
- Çıkarımın ~%14'ü gürültü (TOC satırları, `¶` başlıkları, sayfanın çerez-onay JavaScript'i).
- Katalog HTML'den üretilir; spec'in yeni sürümü cümleleri değiştirirse kimlikler
  değişmez ama YENİ cümleler adjudike edilmemiş kalır (yukarıdaki denetim bunu yakalar).

**Yeniden üretim:**
```
python3 spec-audit/extract_provisions.py spec.html      # katalog
python3 spec-audit/measure_modalless.py spec.html --residual   # okunan kalıntı kümesi
```
✅ **Kaynak SABİTLENMİŞTİR** (2026-08-06 denetiminden sonra): `spec_provisions.json`
içindeki `_source` alanı indirilen HTML'in SHA-256'sını, bayt boyutunu ve spec'in kendi
**"Revised November 26, 2026"** satırını taşır.

🔴 **AMA O HASH ÇAPA DEĞİLDİ — 2026-08-07'de ÇÜRÜTÜLDÜ.** "Hash tutmuyorsa katalog başka
bir metinden üretilmiştir" yazıyordu; ölçüldü ki hash **HİÇBİR ZAMAN tutmuyor**: sayfa arka
arkaya üç kez indirildi, üç farklı özet çıktı. Fark yalnız Cloudflare'in enjekte ettiği iki
satırdı (`data-cfemail` token'ı + `__CF$cv$params` ray id'si). Yani üçüncü bir taraf o
değeri asla yeniden üretemezdi.

✅ **Çapa artık `_source.provisions_sha256`:** adayların kanonik JSON'undan hesaplanır, site
iskeletinden bağımsızdır. İki AYRI indirmede AYNI çıktığı ölçüldü (sayfa özeti farklıyken).
Tutmuyorsa katalog başka bir metinden üretilmiştir ve yüzde o metne ait değildir.
`sha256`/`bytes` alanları kayıtta kalır ama iddiası **"bu baytları gördük"**tür,
doğrulanabilir bir çapa değil.
✅ **UPSTREAM SÜRÜM DE SABİT** (2026-08-07, issue #72): `_source.upstream_commit` +
`upstream_commit_date`, gtfs.org'un render ettiği kaynağa — `google/transit` deposundaki
`gtfs/spec/en/reference.md` — dokunan en yeni commit'i taşır. Bugünkü kayıt
`ac663b57` (2026-04-30).

🔴 **İKİ ALAN AYNI ŞEYİ SABİTLEMEZ, biri diğerinin yerine geçmez:**
| alan | neyi sabitler | sınırı |
|---|---|---|
| `sha256` + `bytes` | **AYRIŞTIRDIĞIMIZ baytlar** (render edilmiş HTML) | site iskeleti değişince de değişir; normatif metin aynı kalabilir |
| `upstream_commit` | o metnin **KAYNAK sürümü** (markdown) | katalog markdown'dan DEĞİL HTML'den üretilir → commit "hangi spec sürümü"nü söyler, "hangi baytlar"ı değil |

🔴 **KİMLİK ÇAKIŞMASI FAIL-OPEN İDİ** (issue #83, 2026-08-07'de kapandı). Kimlik
kısaltılmış SHA-1'dir (32 bit) ve eski kod `if pid in seen: continue` diyordu: iki FARKLI
cümle aynı kimliğe düşseydi ikincisi katalogdan **sessizce** düşerdi — üstelik paydayı
üreten mekanizma budur ve "adjudike edilmemiş hüküm" kapısı bunu göremez (katalogda hiç
görünmeyen bir hüküm öksüz de sayılmaz). Yüzde eksik payda üzerinden "%100" demeye devam
ederdi. Artık farklı anahtarlar aynı kimliğe düşerse üretim **durur**; kimlik 8 hex olarak
KALDI çünkü genişletmek defterdeki 299 kararı geçersiz kılar — o bir MİGRASYON kararıdır.
Çakışma yolu `--selftest` ile zorlanır ve CI'da koşar.

⚠️ Commit çözülemezse `extract_provisions.py` **exit 1** verir; sessizce boş alan yazmaz.
Ağsız üretim için `--no-upstream` vardır ve kayıt bunu AÇIKÇA yazar ("çözülemedi" ile
"hiç denenmedi" ayrımı — `AGN_001` dersi).

### 2.1 Sürüklenme (drift) tespiti — haftalık, issue AÇAR, build KIRMAZ

Katalog canlı bir sayfadan üretiliyor; spec revize edilirse yüzde sessizce eski metne ait
olur. `.github/workflows/spec-drift.yml` haftada bir `spec-audit/spec_drift.py` koşar
(issue #73).

🔴 **HAM SHA-256 KAPISI TEK BAŞINA YANLIŞ ALARM ÜRETİR — ÖLÇÜLDÜ.** İlk tasarım "sayfanın
sha'sı değiştiyse issue aç" idi. 2026-08-07'de sayfanın sha'sı ZATEN farklıydı
(295.559 → 295.827 bayt) ama **katalog birebir aynıydı**: 299 adayın 299'u, aynı kimlikler,
aynı `spec_revision`. Fark mkdocs yeniden derlemesiydi. Kapı ilk koşusunda yanlış alarm
verecekti — yani insanları görmezden gelmeye alıştıracaktı.

Bu yüzden dört sınıf AYRI raporlanır ve yalnız ikisi issue açar:

| durum | anlamı | issue? |
|---|---|---|
| `same` | sayfa da katalog da aynı | hayır |
| `cosmetic` | sayfa değişti, **katalog aynı** | hayır (özete yazılır) |
| `catalogue` | aday eklendi/kayboldu ya da `spec_revision` değişti | **evet** |
| `upstream` | `reference.md`'ye yeni commit girdi (sayfa henüz derlenmemiş olabilir) | **evet** |

⚠️ **Sürüklenme build'i KIRMAZ** (spec revizyonu bu depoda regresyon değil, haberdir) ama
**HİÇBİR SİNYAL ÖLÇÜLEMEZSE KIRAR**: betik **exit 2** döner. Sessizce yeşil kalan bir
denetim denetim değildir — `zip_peek.py` ile aynı ders: *"yok"* ile *"bakılamadı"*
karıştırılmaz.

🔴 **CI SAYFAYA ULAŞAMIYOR — ilk koşumda ölçüldü: HTTP 403.** gtfs.org Cloudflare arkasında
ve barındırılan koşucuları engelliyor (tarayıcı User-Agent'ı da yetmedi). Bu yüzden iş
`--mode upstream` koşar: **`reference.md`'ye dokunan commit'i** izler, ki bu zaten sayfanın
render edildiği KAYNAKTIR. Katalog düzeyindeki karşılaştırma (aday farkı) geliştirici
makinesinde koşar. Mod açıkça verilir; `auto`'nun sessizce düşmesine bırakılmaz — düştüğü
zaman bile rapor ve issue gövdesi hangi sinyalin ölçülMEDİĞİNİ yazar.

Sınıfların hepsi defter bozularak doğrulandı (`--baseline` bayrağı bunun içindir); ağsız
düşüş yolu da ayrıca denendi.

### Bu iddiayı ne çürütür
Spec'te modal taşıyan ama katalogda olmayan **tek bir cümle** göstermek. Bugün bu üç kez
yapıldı (9 + 20 cümle) ve üçünde de payda düzeltildi.

---

## 3. Kural başına kanıt — 7 kapı

Her kuralın kanıtı **testle** bağlanır; "yazıldı" demek yetmez.

| kapı | ne garanti eder | bugünkü durum |
|---|---|---|
| `emit_proof` | Her kuralın notice ürettiği bir fixture var | 13 test · ✅ **borç 0** (2026-08-07, #71; §5.3) |
| `badge_status` | Adjudike edilmemiş hüküm · bayat defter başlığı · **bayat §0 sayıları** · sert kanıtın (rule_id, class) fingerprint'i varsa **exit 1** | ✅ CI'da kapı (2026-08-06; §0/fingerprint denetimi 2026-08-10) |
| `ledger_header_counts_match_catalogue` | Defter başlığı katalogla tutuyor + paya sayılan satırda varsayım yok | ✅ (2026-08-06'da eklendi) |
| `spec_conformance` | Spec metni ile kural davranışı | geçiyor |
| Kapsam defteri | Alan tablosu atomu ↔ kural eşlemesi | **0 açık** |

| `emit_identity` | İki kural aynı olguyu iki kez bildirmiyor | 10 kayıtlı istisna |
| İddia defteri | Kartlardaki spec alıntıları | **0 açık** |
| `field=None` defteri | Alan yazmayan kurallar gerekçeli | 30 kayıtlı |
| `required_columns_match_the_specification` | Zorunlu sütun listeleri spec ile | geçiyor |

`provision_evidence.lock`, kanıt satırı bulunan her sert hüküm için kanıt listesinin
kanonik `(rule_id, class)` çiftlerini fingerprint'ler. Bir kural silinir, eklenir
veya sınıfı değişirse eski adjudication sessizce geçerli kalmaz; `badge_status.py`
exit 1 verir ve hükmün yeniden adjudike edilmesi gerekir. Severity bu fingerprint'e
bilerek dahil değildir.

Bu kapının sınırı açıkça korunmalıdır: fingerprint **kanıtın hükmün tamamını
semantik olarak ölçtüğünü kanıtlamaz**. `P1d9a0191` örneğinde `RCT_006` listesi
değişmeden önce de yalnız `>1` dalını ölçüyordu; kapı bunu kökünde yakalayamazdı.
Kapı yalnız kanıt girdisinin son adjudication'dan beri bayatlayıp bayatlamadığını
denetler.

Ek: `card_consistency` (kart künyesi ↔ registry), `triage_ledger_has_no_stale_open_claims`
(defter ↔ durum makinesi), `file_level_provisions_doc_covers_every_conditional_file`.

**`coverage_debt` = 0** (2026-08-07, issue #71 — defter BOŞ): fixture'ı olmayan canonical
kural kalmadı. ⚠️ **Muafiyet, kanıt yokluğu demek değildir — her biri için kanıtın NEREDE
olduğu yazılıdır.** Bu kural 2026-08-02'de denetlendi: üç girişten birinin ("`ARC_004`")
kanıtı YOKTU, yazılan yer boştu → ayrı bir fatal testi eklendi.
⚠️ **Defterin boş olması "her kural her yolda kanıtlı" demek DEĞİLDİR** — fixture kuralın
BİR emit noktasını kanıtlar. `ARC_022`'nin üç emit noktası ayrıca `integration.rs::arc022_*`
ile ölçüldü. `PROOF_ALLOWLIST`'teki üç fatal-yol kuralı (`ARC_001`/`ARC_004`/`ARC_029`)
borç değildir, kanıtları integration testlerindedir.

**Yeniden üretim:** `cargo test --workspace` (21 suite, exit 0) · `tsc --noEmit` · `vitest` (98/98)

---

## 4. Gerçek veri kanıtı — İKİ KATMAN

🔑 **Bu belgedeki gerçek veri kanıtı iki ayrı katmandan gelir ve ikisi farklı işe yarar.
Karıştırılırsa aşağıdaki 242 sayısı "ellerindeki tek şey bu" diye okunur — değildir.**

| katman | büyüklük | üçüncü taraf doğrulayabilir mi | depoda mı |
|---|---|---|---|
| **Sabit korpus** | 242 feed | ✅ evet — SHA-256 manifesti + `verify_corpus.py` (228/242 hâlâ indirilebilir, §5.5) | ✅ `spec-audit/corpus-evidence/` |
| **Tam katalog koşumları** | 4.318 feed × 12 koşum | ⚠️ kısmen — ilk yedi koşum yayımlandı | ⚠️ `audit-results/` (7 koşum) |

Sabit korpus **küçüktür ama yeniden üretilebilir**; tam katalog koşumları **büyüktür ama
tamamı yayımlanmadı**. Aşağıdaki §4.x sabit korpusun ölçümüdür; kural kapsamı ve sessizlik
rakamları için §5.7 tam katalog koşumunu kullanır.

### 4.0 Sabit korpus koşumu (242 feed, 2026-08-06)

Tek binary, tek tarih (`--today 20260717`), tüm korpus.

```
242 feed · 4 fatal · 0 çökme
276 kural tetiklendi · 317 kural korpusta hiç çıkmadı
R1 yayın engeli taşıyan feed: 46 / 242 (üç yeni feed'in üçü de temiz)
```

**Yeniden üretim:**
```
python3 spec-audit/corpus_batch.py validate --today 20260717 --timeout 900
python3 spec-audit/corpus_batch.py report
```

### 4.1 MobilityData paritesi — bağımsız referansa karşı

Korpustaki her feed için MD'nin kendi doğrulama raporu saklanır ve satır satır kıyaslanır.

```
1446 kıyas satırı → MATCH 1026 · AGG 110 · EXPLAINED 300 · AÇIKLANAMAYAN 10
```

**En yüksek hacimli Kritik·Spec kuralı MD ile BİREBİR aynı sayıyı verdi:**
`STM_056` = `decreasing_or_equal_stop_time_distance` → **3.763.204 = 3.763.204** (mdb-2904).

10 açıklanamayan sapmanın dökümü:
- **5'i tarihe göreli** — MD raporunun doğrulama günü bizim sabit günümüzden farklı.
- **2'si MD kod eşlemesinin kabalığı** — tek MD kodu bizde 6 kurala karşılık geliyor.
- **2'si bilinçli karar** — `ARC_020` DRT muafiyeti, `ARC_017` GTFS-JP sütunları.
- **1'i şekil farkı, boşluk değil** — mdb-3235'in `feed_info.txt`'inde 25 satır var;
  MD semptomu 10 kez bildiriyor, biz kök nedeni bir kez (`FIN_015`).
- **Geriye açık sapma KALMADI** → bölüm 6.

**Yeniden üretim:** `python3 spec-audit/md_parity_audit.py <pairs-dizini>` — girdi dizini
(`notgit/corpus/pairs`) **gitignore'dadır, üçüncü taraf onu indiremez.** Dışarıdan
doğrulanabilir olan çıktıdır: `spec-audit/corpus-evidence/parity_unexplained.csv`
açıklanamayan satırların tamamını taşır.

### 4.2 En yeni kuralların bağımsız doğrulaması

`TRF_022`/`TRF_023` bir feed'de 2.365 bulgu üretti (mdb-2898, İsviçre, 1,4M sefer).
Doğrulama **pipeline'ın kodu kullanılmadan** yapıldı: `calendar.txt` + `calendar_dates.txt`
ayrı bir betikle açıldı (55.058 servis) ve bildirilen her çiftin ortak aktif günü sayıldı.

**2365 / 2365 doğru. Sıfır yanlış pozitif.** Feed'in 132.855 bağlı aktarmasının %1,8'i
gerçekten belirsiz devamlılık taşıyor.

⚠️ Doğrulama betiğinin İLK hâli "12/12 yanlış pozitif" demişti; sebep betiğin mesajdaki
virgülü `service_id`'ye katmasıydı. **Sıfır sonuç verinin değil sorgunun özelliği olabilir.**

### Bu iddiayı ne çürütür
- Korpusta bir feed'de yeni bir kuralın MD'nin ERROR demediği yerde Kritik·Spec vermesi.
- `parity_unexplained.csv`'de yeni bir kuralın görünmesi (bugün **hiçbiri** görünmüyor).

---

## 5. Kanıt tabanının ÖLÇÜLMÜŞ boşlukları

Bunlar bilinen ve kabul edilen eksiklerdir. Rozet iddiası bunlara rağmen yapılıyorsa
okuyucu bunu görerek yapmalıdır.

### 5.0 Bir hükmün "DOLAYLI" sayılması, ölçüldüğü anlamına GELMEZ

2026-08-07'de `Pfedb83cf`/`Pa4c60372` tam bu yüzden düştü: defter *"`ARC_013` yakalar"*
diyordu, `ARC_013` ise yalnız KAPANMAMIŞ tırnağı görüyordu. **DOLAYLI etiketi, komşu
kuralın ihlali GERÇEKTEN ürettiğini gösteren bir ölçüm istemiyordu.** Bugün istiyor:
ihlalli ve geçerli iki feed koşulup bulgu kümeleri karşılaştırılmalı; aynı çıkıyorsa
hüküm ölçülmüyordur. ✅ **Ölçüt 2026-08-07'de MAKİNE-OKUNUR OLDU (issue #87).** `dolayli_evidence.tsv` her hard
DOLAYLI hüküm için ihlalli girdiyi, KONTROL girdisini, komşu kuralı ve testi adlandırır;
`badge_status.py` satırı olmayan, alanı eksik olan ya da var olmayan bir testi gösteren her
DOLAYLI'da **exit 1** verir. Üç yönden de bozularak sınandı.

⚠️ **Kontrol girdisi ZORUNLU** çünkü ihlalli girdi tek başına hiçbir şey kanıtlamaz: komşu
kural her feed'de ateşliyorsa "ölçüm" bir fark göstermez. `Pc3b911a6`'nın mevcut testi tam
bu eksikle duruyordu (yalnız ihlalli girdi) ve tamamlandı; `Pd59e5eaa`'nın ise hiç testi
yoktu — ikisi de artık çift girdili.

### 5.0.1 Akış gövdesinde kapanmamış tırnak — artık bildiriliyor (issue #84)

K1 dört akış dosyasının gövdesini hiç açmaz ve K1'deki gövde tarayıcısı ölü koddu; K2
okuyucuları kapanmamış tırnağı tolere ediyordu. Tek kaçak tırnak dosyanın kalanını yutup
sessiz kalabiliyordu. K2 artık `ARC_013` üretiyor — ⚠️ **akış yolunda FATAL DEĞİL**, gerekçe
`common::arc013_unclosed_stream` doc'unda (K2'nin fatal kanalı yok).

🔴 Yol boyunca İKİNCİ bir ayrışma çıktı: ZIP okuyucusu alan ORTASINDAKİ tırnağı tırnak
başlangıcı sayıp dosyanın kalanını yutuyor, `tokenize_csv` ise düz karakter sayıyordu. Aynı
girdi akış modunda `ARC_013`, tam modda `ARC_033` üretiyordu. İki okuyucu hizalandı.

**Ölçüm:** 20 feed · 75 akış dosyası · kapanmamış tırnak **0**; bulgu farkı 0.

### 5.0.2 Sert tip predikatı HAM değeri ölçmeli (issue #92)

`#85` kimliği ham yaptı; 6. denetim aynı kusurun TİP predikatlarında sürdüğünü gösterdi.
`" https://example.com "` ham hâlde kaçırılmamış boşluk taşır — spec "özel karakterler
doğru kaçırılmalı" der — ama predikat kırpılmış vekili görüyor ve **sert kural susuyordu**;
geriye yalnız `DQ_016` kalite sinyali kalıyordu. Yani `P5f72fb5a`'nın KANITLI olması
normalize edilmiş bir değere dayanıyordu: doğrudan bir kanıt çürütücüsü.

Sert tip alanları (`*_url`, `*_email`, `*_lang`, `*_color`) ve sayısal/tarih/saat okuyucuları
artık `get_lexical_field` ile HAM okunuyor; predikatların İÇ `trim`'i kaldırıldı.
⚠️ **VARLIK ile GEÇERLİLİK ayrı okunur:** `"   "` EKSİK alandır ("zorunludur"), geçersiz
URL değil. Tek okumaya indirmek iki yönden de hata verirdi.

**Ölçüm (20 feed):** URL alanlarında **137 boşluklu hücre** (gerçek feed `mdb-892`,
`route_url`) → **+137 `RTS_005`, hepsi gerçek pozitif**. Diğer tip alanlarında ~24 milyon
hücrede boşluklu **0** (saat 7,98M · koordinat 4,96M · enum/sayı 11,5M · tarih 22.580 ·
renk 4.538) — yani o tiplerde değişikliğin ölçülü maliyeti yok.

🔴 **ÖLÇÜM TUZAĞI (kayda geçsin):** ilk karşılaştırma `CAL_013`/`CAL_021`'de de fark
gösterdi. Sebep değişiklik DEĞİLDİ — o iki kural BUGÜNE bağlı Analytics kurallarıdır ve
"önce" koşusu bir gün önce yapılmıştı. `--today 20260807` ile sabitleyince fark yalnız
`RTS_005` kaldı. **Tarihe bağlı kural varken önce/sonra ölçümü sabit tarihle yapılmalı.**

### 5.0.3 Kimlik semantiği: PK/FK ham sözlüksel değerdir (issue #85)

🔴 5. denetim turu: `get_trimmed_field`/`get_col` HER değeri kırpıyor, ID'ler o kırpılmış
değerden kuruluyordu. Ölçülen iki hâl (`main = 44d516d8`):
- `stops.stop_id=" A "` + `stop_times.stop_id=A` → FK **karşılanıyordu** (uydurma başarı)
- aynı dosyada `A` ve `" A "` → **`STP_001` duplicate** (uydurma çakışma)

Kimlik artık HAM değerdir (`get_raw_field`/`get_col_raw`); 74 satır-haritası ve 20 akış
sitesi dönüştürüldü. ⚠️ **Kırpma boşluk TEŞHİSİNDE kalır** — yalnız boşluktan oluşan bir
`stop_id` hâlâ `STP_002` üretir; aksi hâlde düzeltme bir bulgu kaybederdi. Fazladan boşluk
ayrı kalite sinyalidir (`DQ_016`).

**Ölçüm:** 20 feed · **12.768.237 ID hücresi** tarandı, başında/sonunda boşluk taşıyan
**0**. Yani düzeltme gerçek veride bulgu değiştirmiyor (önce/sonra fark 0); kapattığı şey
gizli bir doğruluk açığıdır, gözlenen bir hata değil.

### 5.1 18 kural korpusta tetiklenmiyor — ama bu "kanıtsız" DEMEK DEĞİL

v0.8.0'dan sonra eklenen 27 kuralın 18'i korpusta hiç tetiklenmedi. **İlk yazımda bunu
"gerçek veri kanıtı YOK" diye kaydetmiştim; ÖLÇÜNCE YANLIŞ ÇIKTI.** Her birinin girdi
dosyası korpusta MEVCUT ve okunuyor:

| kural | gereken dosya | dosyayı taşıyan feed |
|---|---|---|
| `TRP_035` | trips.txt | **239** |
<!-- ⚠️ Bu sütun 239 feed'lik korpusta ölçüldü (08-06'da 242'ye çıktı); sayılar O KOŞUYA
     aittir, güncellenirse yeniden ÖLÇÜLEREK güncellenmelidir, elle çevrilerek değil. -->
| `CAL_025` | calendar.txt | **213** |
| `TRN_017` | translations.txt | 34 |
| `BKR_024` · `XFL_032/033` | booking_rules / location_groups | 18 |
| `ARS_002` | areas.txt | 13 |
| `PTH_030` · `PTH_031` | pathways.txt | 10 |
| `XFL_034` | location_group_stops.txt | 7 |
| `LOC_011` | locations.geojson | 6 |
| `FPD_007` · `NET_004` · `RCT_008` | fare_products / networks / rider_categories | 4 |
| `FMD_004` | fare_media.txt | 3 |
| `SAR_003/004` · `TFR_008` | stop_areas / timeframes | 1 |

Dosyaların gerçekten işlendiği kardeş kurallarla doğrulandı (`FRL_008`, `LOC_006`
aynı feed'lerde ateşliyor). Yani bu 18 kural **gerçek veriyi gördü ve sessiz kaldı**.

**Doğru cümle:** elde **yanlış pozitif kanıtı** var (242 feed'de sıfır), **doğru pozitif
kanıtı** yok (korpusta bu hükümleri ihlal eden feed bulunmadı). Fixture'lar ikincisini
kapatır: her biri kuralın ateşlemesi GEREKEN veride ateşlediğini gösterir.

⚠️ **Gerçekten sıfır olan tek şey:** `fare_leg_join_rules.txt`. **2026-08-06'da bunun
neden sıfır olduğu ölçüldü — korpusun eksikliği değil, dosyanın sahada kullanılmaması:**

1. MobilityData kataloğunda `fares-v2` işaretli, kullanımdan kalkmamış **38 feed'in
   TAMAMI** tarandı (`spec-audit/zip_peek.py` — zip'in merkezî dizinini HTTP Range ile
   okur, tam indirme yapmaz). **38/38 bakılabildi, taşıyan: 0.**
2. MobilityData'nın kendi **GTFS Features Adoption Tracker**'ı 22 GTFS dosyasını izliyor —
   `fare_leg_rules`, `fare_transfer_rules`, `fare_media`, `fare_products`,
   `rider_categories` dahil. **`fare_leg_join_rules.txt` listede YOK.**

**Sonuç:** dosya spec'te tanımlı ama pratikte benimsenmemiş. `FLJ_001..004` için gerçek
veri kanıtı **bugün elde edilemez**; kanıt fixture'lardır ve dördünün de fixture'ı vardır
(`emit_proof.rs:346-370`), borç defterinde değiller. ⚠️ Kalıcı risk kayıtlıdır: FLJ ağ
alanları BİRLEŞİK kümeye çözülür, `NET_002` yalnız `networks.txt`'e — karıştırılırsa kural
ya hiç ateşlemez ya geçerli veride ateşler. Gerçek veri çıkana dek bu ayrım yalnız
fixture ile korunuyor.

### 5.2 Korpusun kendisi taze değil
Zip'lerin çoğu 2026 Temmuz'da indirildi (3'ü 6 Ağustos'ta). Feed'lerin güncel hâli farklı
olabilir.

**2026-08-06'da korpus 239 → 242 feed'e çıkarıldı** (mdb-13 San Diego MTS · mdb-1246 Santa
Barbara MTD · mdb-3109 Benton Area — üç AYRI üreticiden). Etkisi ölçüldü: Fares v2 dosya
kapsamı yaklaşık iki katına çıktı (`fare_media` 1→3, `fare_products` 2→4, `networks` 2→4,
`rider_categories` 2→4, `fare_leg_rules` 2→4), Flex dosyaları +1. **Ama 18 kuralın hiçbiri
yine tetiklenmedi** — yeni feed'ler temiz. `fare_leg_join_rules.txt` hâlâ sıfır.

### 5.3 Fixture varlığı = emisyon kanıtı, SEMANTİK TAMLIK kanıtı değil
`emit_proof` her kural için "beklenen `rule_id` üretilen notice kümesinde var mı" sorusunu
yanıtlar. **Tek başına şunları doğrulamaz:** kuralın bütün mantıksal dalları · sınır
değerleri · yanlış pozitif üretmemesi · hükmün tamamının mı yoksa bir bölümünün mü
ölçüldüğü. (`Pd84a0bcb` tam bu boşluktan geçmişti: `LOC_011`'in fixture'ı yeşildi ama
hükmün dörtte biri ölçülmüyordu.) Sınır değerleri ve yanlış-pozitif tarafı ayrı
`integration.rs` testleriyle ve korpus koşumuyla kapatılır — kural bazında değil.

✅ **Fixture borcu 7 → 1** (issue #71, 2026-08-07). Denetim "hâlâ 7" dediğinde listenin
GEREKÇELERİ incelendi ve çoğu yanlış çıktı:

| kural | eski gerekçe | gerçekte |
|---|---|---|
| `OPR_024` | inline yazılamaz | eşik zaten `ValidatorConfig`'te → `fx_cfg` |
| `VAT_006` · `STM_043` | inline yazılamaz | 50 / 201 satır yetiyor → `fx` |
| `SHP_026` · `STM_044` | inline yazılamaz | eşik SABİT KODLUYDU → config'e taşındı, `fx_cfg` |
| `ARC_027` | inline yazılamaz | zip ÜST VERİSİ gerekiyordu → harness'a `unix_permissions` eklendi |

⚠️ Eşik taşımaları **varsayılan davranışı değiştirmedi**; tek amaç kanıt yazılabilmesiydi.

✅ **`ARC_022` de 2026-08-07'de kapandı → borç 0.** Eşiği `k1_parse.rs`'te sabit kodluydu ve
K1'in `parse()`'ı `ValidatorConfig` almıyordu; imza `parse(&[u8], &ValidatorConfig)` oldu ve
aynı alan K2'nin iki akış yoluna (`stop_times`, `shapes`) da bağlandı — knob'ı yalnız K1'e
bağlamak, 1M satırı gerçekte aşan iki dosyada onu sessizce etkisiz bırakırdı.

🔴 **YEDİ KAYDIN YEDİSİ DE "yazılamaz" ETİKETİYLE DURUYORDU VE YEDİSİ DE DENENİNCE DÜŞTÜ.**
Defterdeki gerekçe bir ölçüm değil tahmindi. Bu dosyaya yeni satır eklenecekse gerekçe
DENENMİŞ olmalı.

✅ **Bu turda açılan boşluk AYNI GÜN kapandı (issue #75):** `trips.txt` ve
`calendar_dates.txt` K1'de stream ediliyordu ve K2'de ARC_022 emit noktaları yoktu → kaç
satır olursa olsun kural susuyordu. Denetim `k2/mod.rs`'te tek geçişe toplandı.
🔴 **Boşluk teorik değildi:** İsviçre feed'inde (`mdb-2898`) 8.442.424 satırlık
`calendar_dates.txt` ve 1.521.317 satırlık `trips.txt` sessizce geçiyordu. Korpus ölçümü
(12 aday feed, zip merkezî dizini taramasıyla seçildi): **4 yeni bulgu, kayıp yok**;
27 feed'e ulaşılamadığı için bu bir ALT SINIRDIR.

### 5.4 "304/304" ÇAPA kapsamıdır, semantik tamlık değil

**2026-12-12: 300 → 304.** Ham atom 302 → 306, ikisi hatalı üretim (`transfer_type`,
`continuous_drop_off`). Yeni dördü: `licenses.txt` `license_spdx_id` (koşullu yasak → `LIC_001`/`LIC_002`),
`custom_license_url` (koşullu yasak → `LIC_001`/`LIC_002`; biçim → `LIC_009`) ve `transfers.txt`
`min_transfer_time` (koşullu zorunlu → `TRF_005`). `attributions.attribution_id` benzersizliğini
`DQ_021` (Spec) ölçer; dosya başına özet 2026-09-21'den beri `field` taşımadığı için
`spec_coverage_ledger.txt`'te tek satır olarak görünür. Kural boşluğu değildir.

🔴 **2026-08-07 (issue #82): bu sınır SOMUTLANDI.** Dış okuma, bir alanın Spec kuralına
çapalı olmasına rağmen o alanın TİP PREDİKATININ temsil ettiği standarttan geniş
olabileceğini altı somut örnekle gösterdi ve altısı da doğrulandı:

| yardımcı | kabul ediyordu | artık |
|---|---|---|
| `looks_like_bcp47` | `123` (sayısal dil kodu) | birincil alt etiket ALFABETİK; bölge `419` hâlâ geçerli |
| `parse_service_date` | `20261340` → `(2026,13,40)` | takvim geçerliliği (artık yıl dahil) |
| akış `calendar_dates` | `20260231` (ay≤12, gün≤31) | AYNI ortak yardımcı |
| `FAR_003`/`FPD_003` | `ZZZ` (üç büyük harf) | ISO 4217 aktif kod listesi |
| `parse_f64`/`parse_f64_col` | `NaN`, `inf` | yalnız SONLU değerler |
| `parse_gtfs_time` | `1:2:3` | dakika/saniye İKİ basamak |

⚠️ **Saate basamak sınırı KONMADI** — ilk taslak koydu ve `TFR_006` testi düştü; asıl mesele
testin kendisi değildi: servis günü notasyonunda saat 24'ü aşar (raylı feed'lerde 30:37,
38:10 ölçüldü) ve çok günlü tren seferleri üç basamağa taşabilir. Saati kısıtlamak GEÇERLİ
veriyi reddetmek olurdu.

**5. denetim turu, `#82`'nin KALINTILARI (2026-08-07):**
- `looks_like_bcp47` artık **RFC 5646 well-formed** sözdizimi ölçüyor.
  🔴 **6. denetim (issue #82 yeniden açıldı) bunda bir kalıntı buldu:** `i-` öneki AÇIK bir
  ad alanı sanılıyordu, `i-foo`/`i-whatever` geçiyordu. RFC'de `i-*` sabit bir IANA
  kaydıdır. Grandfathered etiketler artık ÜRETİLMİŞ tablodan geliyor (26 etiket, kayıt
  defteri tarihi + SHA-256 dosyada, drift CI'da). ⚠️ Bunu kartta yazılı `zz-ZZ`
  kalıntısıyla karıştırmamalı: o well-formed ama kayıtsız (bilinçli kabul); `i-foo`
  well-formed BİLE DEĞİLDİ. Eski hâli `en-a`
  (uzantısı olmayan singleton), `en-a-b-c` ve **yinelenen singleton** `en-a-bbb-a-ccc`
  kabul ediyordu. ⚠️ **Well-formed ≠ valid:** IANA defterine bakılmaz, `zz-ZZ` sözdizimsel
  olarak geçerlidir; kart bunu iddia etmez.
- ISO 4217 tablosu artık **ÜRETİLMİŞ**: kaynak SIX `list-one.xml`, yayın tarihi ve SHA-256
  dosyanın başında, üretici `spec-audit/gen_iso4217.py`, sürüklenme denetimi CI'da.
  🔴 **Elle yazılmış listem YANLIŞTI:** `BGN`'yi aktif sayıyordum, oysa 2026-01-01
  listesinde Bulgaristan EUR kullanıyor. Ayrıca `iso4217_minor_unit` "0/2/3 dışında değer
  yok" varsayıyordu — `CLF` ve `UYW` **4** ondalıklıdır. Fonksiyon artık `Option<u8>`
  döner: kod geçerliliği ile ondalık AYRI kavramdır ve `XAU` gibi ondalığı tanımsız
  (`N.A.`) kodlar geçerli olduğu hâlde ondalık denetimine girmez.

**Aynı sınıftan iki düzeltme daha (issue #79, #80):**
- **5. denetim (issue #79) entity tarafını çürüttü:** `ARC_032` altı entity adı tanıyordu,
  `&copy;`/`&reg;`/`&euro;`/`&mdash;` kaçıyordu. Tablo artık ÜRETİLMİŞ (WHATWG
  `entities.json` · 2.125 ad + 106 noktalı virgülsüz eski ad · SHA-256 dosyada · drift CI'da).
  Ölçüm: 54.076.644 hücre tarandı, noktalı virgülsüz biçimden 0 bulgu; bulgu farkı 0.
- `ARC_032`'nin HTML etiket listesi 26 addan **HTML5'in tamamına** çıktı; `<script>`,
  `<section>`, `<iframe>`, `<style>` eski listede yoktu. Liste hâlâ kapalı — hüküm "HTML
  etiketi" der ve `<Bilinmiyor>` bir HTML etiketi değildir; fark, listenin artık standardın
  ALT KÜMESİ değil KENDİSİ olması.
- `looks_like_url` artık kaçırma yarısını da denetliyor. `Url::parse` bunu kanıtlamıyordu:
  ölçüldü ki `a b`, `a"b`, `a<b>`, `a\b` ve hatta BOZUK `%zz` için `Ok` dönüyor ve girdiyi
  sessizce normalize ediyor.
  🔴 **İlk turda ASCII dışını "IRI yaygın" diyerek kabul etmiştim — 5. denetim (issue #80)
  bunu çürüttü.** O bir ÜRÜN toleransıydı; hükmün atıf yaptığı W3C URI belgesi URI'yi ASCII
  olarak tanımlar, yani çıplak `ü` kaçırılmamıştır. Ölçü artık spec'in ölçüsü
  (`url_strict_ok`); yüzde kodlanmış eşdeğer ve punycode alan adı geçerli kalır.
  **Tolerans ile doğrulama karıştırılamaz** — ayrı bir toleranslı predikat de eklenmedi,
  çünkü çağıranı olmayacaktı.

  🔴 **`is_ascii()` KAPISI 2026-08-16'da KALDIRILDI (#144) — yukarıdaki paragraf ARTIK
  GEÇERLİ DEĞİL, tarihçe olarak bırakıldı.** Gerekçe "tolerans" değil, HÜKMÜN YANLIŞ
  OKUNMASIDIR: madde *"any **special characters** … correctly escaped"* der ve `ü`, `ş`,
  tam genişlikli `ｗ` RFC 3986'nın ayraç kümesinde değildir. Belirleyici ölçüt, değerin
  **deterministik kanonik ASCII karşılığının** olmasıdır — NFKC, punycode ve yüzde kodlama
  üçü de tek anlamlıdır, oysa `a b` için ayrıştırıcı bir yorum UYDURUR. Üç gerçek hata modu
  (çıplak ayraç · bozuk `%zz` · şema yokluğu) `is_ascii()` olmadan da yakalanıyor.
  ⚠️ **Yukarıdaki "20 feed · 12.897 URL · ASCII dışı 0" ölçümü kapıyı haklı çıkarmak için
  kullanılmıştı ve TAM KATALOG KOŞUMU BUNU ÇÜRÜTTÜ** (4.259 feed): örneklemde uluslararası
  URL yokmuş. Gerçek vakalar `jbda-chikumacity-chikumajunkanbus` (tam genişlikli `ｗｗｗ`) ve
  `mdb-2898` (`thyon4vallées.ch`). Maliyet asimetriktir: geçerli bir IDN adresine KRİTİK·Spec
  demek geçerli feed'i REDDEDER. `P5f72fb5a` KANITLI kalır — kaçış hükmünü `url_escaping_ok`
  hâlâ katı ölçüyor; ölçülen şey daralmadı, hükmün kapsamadığı bir kısıt kalktı.
  **DERS: bir kapıyı "hiçbir feed'i etkilemiyor" diye haklı çıkaran ölçüm, örneklemin o
  vakayı içermediğini de gösteriyor olabilir.**

**Ölçüm:** 20 rastgele korpus feed'i, önce/sonra: **fark 0** (URL tarafında 12.897 URL
tarandı, hiçbirinde çıplak özel karakter ya da bozuk yüzde kaçışı yok). Yani yeni yanlış pozitif yok;
bu örneklemde doğru pozitif de yok (aranan bozukluklar nadir). 20 feed bir ALT SINIRDIR,
korpusun tamamı değil.


Alan tablosu ekseni `Presence`/`Type`/`Primary Key` sütunlarından **kaba atomlar** üretir.
Kapsamadıkları: düzyazı koşulları · dosyalar arası koşullar · sefer içi tutarlılık ·
GeoJSON iç yapı koşullarının tamamı. Bir alana Spec notice çapalanması, o alanın ilgili
hükmünün gerçekten karşılandığını **göstermez** (çapa ALAN düzeyindedir, ATOM düzeyinde
değil — 2026-08-05 triyajı bu yüzden 12 boşluk buldu).

**Söylenebilir:** *"Üretilmiş 304 geçerli alan atomunun tamamında en az bir Spec notice
çapası var."*  **Söylenemez:** *"Alan tablosundaki 304 hükmün her biri semantik olarak
eksiksiz uygulanıyor."*

### 5.5 Korpus kanıtı — ✅ ARTIK DIŞARIDAN DOĞRULANABİLİR (2026-08-07)
Dış denetim haklıydı: komutlar `notgit/` altındaki dosyalara işaret ediyordu ve o klasör
`.gitignore`'da; korpus rakamları **geliştirici beyanıydı**. Kapatıldı.

Depoya ALINAN (`spec-audit/`):
| dosya | ne |
|---|---|
| `corpus-evidence/corpus_manifest.csv` | 242 feed · her zip'in **SHA-256**'sı · bayt boyutu · indirme URL'i · URL'in son ölçülen durumu |
| `corpus-evidence/rule_stats.csv` | koşumun kural bazında çıktısı |
| `corpus-evidence/parity_unexplained.csv` | MD paritesinde açıklanamayan 10 satır |
| `corpus-evidence/fatals.csv` | 4 fatal feed |
| `corpus-evidence/verify_corpus.py` | üçüncü tarafın hash doğrulaması + indirme |
| `corpus_batch.py` · `md_parity_audit.py` | koşum ve parite betikleri (gizli bilgi taşımaz; MD token env/gitignore'dan okunur) |

Depoya ALINMAYAN: zip'lerin kendisi (**2,33 GB**).

⚠️ **ÜÇÜNCÜ TARAF ARTIK 242/242'yi İNDİREMEZ — 14 URL öldü (2026-08-12 ölçümü).** 242
URL'in tamamı HEAD ve Range GET ile denendi; 228'i indi, 14'ü ikisinde de 404 verdi
(hepsi MobilityData `mdb-latest` kovasından düşmüş: `mdb-2360`, `mdb-2875`, `mdb-2904`,
`mdb-2929`, `mdb-3133`, `mdb-3135`, `mdb-3220`, `mdb-3221`, `mdb-3230`, `mdb-3235`,
`mdb-3354`, `mdb-3355`, `mdb-3357`, `mdb-3358`). Bu feed'ler korpusta **vardı ve ölçüme
girdi**; satırları manifestte sha256'larıyla birlikte DURUYOR, yalnız `url_status` alanı
`dead_404`. Satırı silmek ölçümün yapıldığı kümeyi geçmişe dönük değiştirir ve bayt
kimliğini yok ederdi. Yani korpus **242 feed'dir**; yeniden kurulabilirliği 228'dir.

🔴 Aynı ölçümde `verify_corpus.py --download`'ın bir kusuru da bulundu: `curl` `-f`
bayrağı olmadan çağrılıyordu, 404'te **exit 0** dönüp hata gövdesini (92 bayt JSON)
`.zip` diye diske yazıyordu. O sahte dosya sonra hash adımına girip *"değişmiş — yayıncı
güncellemiş, hata DEĞİL"* diye raporlanıyordu; yani **ölü URL, tazelenmiş feed gibi
görünüyordu**. `-f` eklendi, başarısız indirmenin artığı siliniyor, ölü/başarısız feed'ler
ayrı ayrı sayılıp çıkış kodu 1 veriliyor.

**Üçüncü taraf zinciri:**
```
python3 spec-audit/corpus-evidence/verify_corpus.py --download <dizin>
python3 spec-audit/corpus-evidence/verify_corpus.py --zips <dizin>     # SHA-256 karşılaştır
python3 spec-audit/corpus_batch.py validate --dir <dizin> --today 20260717
python3 spec-audit/corpus_batch.py report --dir <dizin>
# üretilen rule_stats.csv ↔ corpus-evidence/rule_stats.csv
```
Bugün üreticide doğrulandı: **242/242 birebir aynı** ve **242/242'sinin indirme URL'i var.**

⚠️ İlk sürümde İKİ feed'in (`PID_GTFS`, `ch-odv-flex`) `download_url` alanı BOŞTU ve
`verify_corpus.py` onları sessizce atlıyordu — yani üçüncü taraf tam korpusu kuramıyordu
ama bunu fark etmiyordu. 2026-08-07 denetimi yakaladı. Artık: manifest `build_manifest.py`
çıktısıdır (katalog → `plan.csv` → gerekçesi yazılı `EXTRA_URLS` sırasıyla), URL'siz feed
kalırsa üretici **exit 1**, `--download` da **exit 1** döner. Sessiz atlama kaldırıldı.

⚠️ **Kalan sınır:** feed'ler CANLI URL'lerden gelir. Yayıncı dosyayı güncellerse hash
tutmaz — bu bir başarısızlık değil, korpusun bir ANLIK GÖRÜNTÜ olduğunun kanıtıdır.
`verify_corpus.py` "değişmiş" ile "bozuk"u ayrı raporlar; yalnız hash'i tutan feed'ler
için üretilen sayılar bizimkiyle karşılaştırılabilir.

### 5.6 Yanlış pozitif kapısı SEKİZ sentetik feed'e dayanıyor
`spec_conformance.rs`'teki "geçerli feed" matrisi sekiz senaryodur (klasik `stop_id` ·
Flex `location_id` · Flex `location_group_id` · duraksız Flex · negatif ücret indirimi ·
`routes.network_id` · yalnız `calendar_dates` · gece yarısı sonrası raylı sefer) ve bu
feed'lerde Spec/Kritik notice çıkmamasını doğrular. **İyi bir regresyon kapısıdır ama
593 kural için genel yanlış-pozitif kanıtı değildir.**

### 5.6.1 Faz 3 — yoğunlaşma triyajı: bulguların İÇİNE bakıldı
Faz 2 şunu sordu: *"kural ateşlemesi gerektiğinde ateşliyor mu?"* Aynanın öteki yüzü —
*"susması gerektiğinde susuyor mu?"* — ayrı bir eksendir ve mutasyonla ölçülemez; ölçmek
için ÜRETİLMİŞ bulgunun içine bakmak gerekir.

**Yöntem:** korpusun 11,6M bulgusunun tamamı okunamaz. Bunun yerine **yoğunlaşma** hedef
alındı: bulgusunun **%90'dan fazlası TEK feed'de** toplanan ve 1000'den çok bulgu üreten
**28 kural**. Bu, yanlış pozitifin imzasıdır — gerçek kusurlar korpusa yayılır, kural
hatası tek üreticinin alışkanlığına kilitlenir. Her kural için baskın feed'inden **İLK 5
BULGU** okundu (sayı değil örnek — bu projenin kayıtlı dersi) ve kural kartına/spec'e
karşı karar verildi. Defter: `spec-audit/fp_adjudication.tsv`, makine-okunur `verdict`
sütunuyla.

**Sonuç: YANLIŞ POZİTİF YOK.** 26 kural örneklendi (biri `mdb-2904`'e bağlı olduğu için
adjudike edilemedi — o feed kullanıcı talimatıyla koşum dışı), 24'ü **TRUE_POSITIVE**.
Ama iki **ATIF** kusuru çıktı ve ikisi de düzeltildi:

| kural | bulgu | karar |
|---|---|---|
| `TRN_002` | `mdb-2933`'te 21.425 | **Hepsi `TRN_001`'in TÜREVİ.** Üretici `table_name` sütununa `stops.txt` yazıyor (spec uzantısız ad ister → `TRN_001` DOĞRU ateşliyor); tablo bilinmeyince izinli alan listesi BOŞ dönüyor ve her alan adı "geçersiz" sayılıyordu. **İlişki kartta YAZILIYDI ama `blocks`'a bağlanmamıştı.** Düzeltildi: tablo bilinmiyorsa `TRN_002` çalışmaz. |
| `TRF_016` | `mdb-1859`'da 5.204 | **Hepsi `TRF_012` ile AYNI SATIRLARDA.** İki kart da temiz bir ayrım yazıyor — bağlamsız durak çifti `TRF_012`, trip/route bağlamlı anahtar `TRF_016` — ama ayrımın YALNIZ YARISI koddaydı: `TRF_012` bağlam taşıyanları eliyordu, `TRF_016` hiçbir şeyi elemiyordu. Düzeltildi: bağlamsız satırlar atlanır. |

**Toplam 26.629 türev/mükerrer bulgu kaldırıldı.** İkisi de aşırı-bastırma testiyle
korunuyor (`trn_002_still_fires_when_the_table_is_known_but_the_field_is_not` ·
`trf_016_still_fires_on_a_duplicate_that_carries_trip_context`), ve `TRF_016`'nın ayrımı
her iki yönde de birim testle çapalı.

🔴 **DESEN — Faz 2 ile AYNI:** kuralların predikatı doğru çıktı, kusur **kurallar
hakkındaki muhasebede**ydi. Faz 2'de bayat defterler ve yanlış enum yorumları; Faz 3'te
belgelenmiş ama makineye bağlanmamış iki ilişki. **Bir karta yazılmış ilişki, kodda
uygulanmış demek değildir.**

⚠️ **BU BİR FP-YOKLUĞU KANITI DEĞİLDİR.** Söylenebilir: *"En yüksek FP riski taşıyan 28
kuralın 26'sı örneklendi, yanlış pozitif çıkmadı, iki atıf kusuru düzeltildi."*
Söylenemez: *"287 tetiklenen kuralda yanlış pozitif yoktur."* Yayılmış (yoğunlaşmamış)
kuralların bulguları HİÇ okunmadı.

### 5.7 Kuralların üçte biri korpusta hiç tetiklenmiyor — ve bu ARTIK TRİYAJLI
**417 kural tetikleniyor, 183 kural hiç çıkmıyor** (600 kural; 12. tam katalog koşumu,
`32587015142`, 2026-08-22). Yani kuralların yaklaşık **%30'u** için gerçek veri üzerinde
doğru-pozitif gözlemi YOK.

> 📌 Bu oran 242 feed'lik korpusta çok daha kötüydü (287 tetikleyen / 308 sessiz, 2026-08-16).
> Tam katalog koşumları sessiz kural sayısını 308'den 183'e indirdi — kural eklendiği için
> değil, korpus 242'den 4.318 feed'e çıktığı için.

🔴 **Ama "sessiz" ile "kanıtsız" AYNI ŞEY DEĞİL, ve bu ayrım artık ölçülmüş durumda.**
`spec-audit/silent_rules.tsv` her sessiz kural için sessizliğin SEBEBİNİ makine-okunur
etiketle taşır ve **47'si gerçek feed MUTASYONUYLA ölçülmüştür** (`crates/pipeline/tests/
real_feed_mutation.rs`, 51 test). Sessizliğin dört sebebi:

| etiket | ne demek |
|---|---|
| `SELECTION_BIAS` | Kural doğru; ihlali taşıyan feed YAYIMLANMAZ. `agency_name` eksik feed katalogda olmaz. **Korpusu büyütmek bu kovayı ASLA açmaz.** |
| `THIN_FEATURE` / `NO_FEATURE` | Kuralın dosyası korpusta ≤5 feed'de ya da hiç yok (ör. `stops.stop_access` **242 feed'in hiçbirinde YOK**). |
| `CROSS_FILE` | Dosya çapası türetilemiyor; kural dosyalar arası. |
| `PREDICATE_SUSPECT` | Dosya bol, hata makul, yine de sıfır → **asıl şüphe kovası**. |

### 5.7.1 Faz 2 — mutasyon kanıtı, KARAR GEREĞİ 47 ölçümde durduruldu
**Sessizlik doğru kuralı bozuk kuraldan ayırt etmez.** Fixture da ayırt edemez: fixture
kuralın ateşleyebildiğini kanıtlar, gerçek okuyucu yolunda doğru davrandığını değil
(#75'te `ARC_022`'nin fixture'ı yeşilken İsviçre feed'inde 8,4M satır sessizce geçiyordu).
Ayırt eden tek şey **gerçek feed + enjekte edilmiş kusur**.

**Ölçülen 47 kural, SIFIR bozuk predikat.** İki aşamada:

1. **Hedefli (35 kural, #127·#129·#130·#131 + fatal yolu + POST_BASELINE).** Bilerek EN
   ŞÜPHELİLERDEN seçildi: sıkılaştırılmış predikatlar (`SHP_005`), onarılmış `Err(_) =>
   None` yutma sınıfı (`STM_058`), bilinen bastırma belirsizliği (`STP_005`).
   `PREDICATE_SUSPECT ∧ Kritik∧Spec` kovası **25/25 kapandı**.
2. **Katmanlı RASTGELE örneklem (12 kural, 2026-08-16).** Yukarıdaki seçim YANLI olduğu
   için sonucu kalana taşımıyordu. Kalan üç kovadan (`SELECTION_BIAS` · `CROSS_FILE` ·
   `THIN_FEATURE`, hepsi Kritik∧Spec) tohumu sabit çekim:
   `random.Random(20260816).sample(sorted(pool), 4)`. **12/12 doğru.**

🛑 **KARAR: Faz 2 burada DURDURULDU — eksik bırakılmadı.** Gerekçe ölçülmüş: 47 kuralın
hiçbirinde bozuk predikat çıkmadı, ve o 47'nin bir kısmı YANLI OLMAYAN çekimden geliyor.
Kalan 261 kuralın önsel riski, bilerek şüpheliden seçilen 35'ten DAHA DÜŞÜKTÜR. Tüketmek
yerine örneklemek savunulabilir; örneklem bir kusur bulsaydı kalanı ölçmek için gerekçe
olurdu, bulmadı.

⚠️ **BU BİR TAMLIK İDDİASI DEĞİLDİR.** Söylenebilir: *"47 kural gerçek feed mutasyonuyla
ölçüldü, hiçbirinde bozuk predikat yok; kalan sessizliğin sebebi etiketli."* Söylenemez:
*"593 kuralın predikatı doğrudur."*

🔬 **Yöntemin kendi dersleri** (hepsi ölçümle bulundu, tekrarlanmaması için yazılı):
- **Feed'i BOYUTA göre seçmek İÇERİĞE göre seçmek değildir.** Hedef sütunun DOLU olduğu
  ölçülmeli: 19 feed `start_pickup_drop_off_window` başlığını taşıyor ama yalnız 7'sinde
  değer var; `mdb-2848` `from_trip_id`'yi 141.458 satırın hepsinde boş bırakıyor.
- **Fark ölçütü "yalnız hedef kural" DEĞİL**, "hedef görünmeli + kalan her id açıklanmalı"
  — kaldırmalar dahil. Flex mutasyonunda `PDW_006` KAYBOLUYOR; yasaklasaydık o mutasyon
  yazılamazdı.
- **Kardeş-kural kontrolü ancak baseline TAZEYSE kanıttır.** `TRN_006`'nın ateşlediğine
  dayanan argüman, o kural `67fc99b0` ile susturulunca çürüdü.
- **Başlığı normalize et:** `ch-odv-flex` BOM yazıyor ve başlığında `, location_id`
  var — ham karşılaştırma çalışan kuralı bozuk gösterir.

### 5.8 Mevcut kapılar İKİ GERÇEK SEMANTİK HATAYI kaçırdı
2026-08-06'da bulunan `SHP_028` (eşik derece olarak uygulanmıştı, metre olmalıydı) ve
`STM_036` (`<` kullanıldığı için eşit `stop_sequence` kaçıyordu) hataları **fixture ağıyla
değil, korpus koşumu ve MD paritesiyle** ortaya çıktı. Bu, fixture'ın şu soruyu
yanıtladığını gösterir: *"kural herhangi bir veride ateşleyebiliyor mu?"* — ama şunu
GARANTİ ETMEZ: *"kural tüm sınır durumlarında doğru predikatı mı uyguluyor?"*

### 5.9 Yumuşak eksende 2 açık boşluk
`agency_lang` varlık tavsiyesi ve bağlı seferlerde coğrafi yakınlık tavsiyesi. İkisi de
**Quality** sınıfına ait; yayın kapısını (R1 = `Spec ∧ Kritik`) etkilemez.

---

## 6. Korpus koşumunun bulduğu iki hata — İKİSİ DE DÜZELTİLDİ

İkisi de bugünkü işten önce vardı; korpus koşumu görünür kıldı ve aynı gün kapatıldı.
Her ikisi de **MD'ye karşı birebir pariteyle** doğrulandı.

| feed | MD | önce | sonra | kök neden |
|---|---|---|---|---|
| mdb-1840 | `equal_shape_distance_diff_coordinates` = 2 | `SHP_028` = 7 | **2** ✅ | Eşik DERECEYLE ölçülüyordu (`max(\|Δlat\|,\|Δlon\|) ≥ 1e-5`), yorumda "≈1,1 m" yazıyordu. 1e-5 derece boylam yalnız ekvatorda 1,1 m'dir; Fransa'da (49,6°) 0,72 m'ye iner. Haversine ile **metreye** çevrildi. |
| mdb-1229 | `unsorted_stop_times` = 24 | `STM_036` = 0 | **24** ✅ | Feed'in 24 seferinin TÜM satırlarında `stop_sequence=0`. Predicate `seq < last` arıyordu; **eşitlik iki dala da girmiyordu**. Spec *"values must increase"* der → `<=` yapıldı. |

**Regresyon ölçümü:** düzeltmelerden sonra korpus yeniden koşuldu (aynı binary, aynı tarih,
aynı 239 feed — korpus o tarihte 239'du, 08-06'da 242'ye çıktı). **Değişen kural sayısı: 3** — ve üçü de dokunulan kurallar
(`SHP_028` 16→8 feed · `SHP_029` 24→23 · `STM_036` 30→31, tam **+24**, yalnız mdb-1229).
Yan etki yok.

⚠️ `SHP_028` iki feed'de ARTTI (mdb-1830 +9, mdb-1158 +2) ve bu **beklenen**: eksen-maksimumu
metriği ÇAPRAZ kaymayı olduğundan küçük ölçüyordu (Meksika'da Δ=8,9e-6 derece → gerçek
1,24 m). Eski metrik yüksek enlemde yanlış pozitif, çapraz kaymada yanlış negatif
üretiyordu; metre eşiği ikisini birden düzeltir.

### Kalan 10 sapmanın tamamı sınıflandırılmıştır
4× `expired_calendar` ve 1× `big_gap_in_service` (tarihe göreli) · 2× `number_out_of_range`
(MD kod eşlemesinin kabalığı) · `ARC_020` ve `ARC_017` (bilinçli karar) · `FIN_018`
(kök neden `FIN_015` ile bir kez bildiriliyor).

---

## 7. Yöntemin kendisine dair iki uyarı

Bu proje aynı hataya iki kez düşmemek için hataları sınıf olarak adlandırıyor. Kanıt
tabanını okuyanın bilmesi gereken ikisi:

1. **"Kapsam dışıdır" diyen bir kod yorumu, kararın VERİLDİĞİNİ gösterir — hükmün
   KARŞILANDIĞINI değil.** `PTH_026`'nın yanında böyle bir yorum duruyordu ve altındaki
   hükmü ölçen başka kural yoktu; `PTH_031` bugün o boşluğu kapattı. **Defterle
   bağlanmamış her muafiyet sessizce kaybolur.**
2. **Bir baseline'ın DOSYA TARİHİ, VERİSİNİN tarihi değildir.** Korpusun eski
   `rule_stats.csv`'si 1 Ağustos tarihliydi; sonuçların 229/231'i **17 Temmuz**'dandı.
   Bu yüzden bugünkü koşumdan önce hiçbir "regresyon" kıyası geçerli değildi.
   Bugünkü koşum **ilk tutarlı baseline**dır.

---

## 8. Özet — dürüst cümle

> Spec'in alan tablosundan makine ile çıkarılan **304 geçerli atomun tamamında en az bir
> Spec notice çapası** vardır (semantik tamlık DEĞİL); düzyazı ekseninde kataloglanan 305
> adaydan feed'den doğrulanabilir **148 sert hükmün 148'i** ölçülmektedir (**%100**).
> Kurallar 242 feed'lik bir korpusta koşulmuş, MobilityData referans doğrulayıcısıyla 1446
> satırda kıyaslanmış ve **10 açıklanamayan sapma** kalmıştır.
>
> Kuralların yarısı korpusta hiç tetiklenmiyor; bu sessizliğin sebebi artık kural bazında
> ETİKETLİ (`silent_rules.tsv`) ve **47 kural gerçek feed mutasyonuyla ölçülmüştür —
> hiçbirinde bozuk predikat çıkmamıştır** (§5.7.1). Bunların 12'si tohumu sabit RASTGELE
> örneklemdir, yani sonuç yalnız "şüpheli seçilenler"e dayanmaz. **Söylenemez:** *"593
> kuralın predikatı doğrudur."* Ölçülen 47'dir; kalan 261 için sessizliğin SEBEBİ bilinir,
> predikatın doğruluğu bilinmez.
>
> **Düzyazı ekseninde %100 iddiası GEÇERSİZDİR.** 2026-08-06 bağımsız denetimi bir hükmün
> yanlışlıkla kapsam dışı bırakıldığını (`Pa1fdaa0d` — gerekçe mimari eksikti, hüküm feed'den
> doğrulanabilir) ve bir hükmün kısmi uygulamayla kapatılmış sayıldığını (`Pd84a0bcb` —
> `LOC_011` OpenGIS 6.1.11'in dört maddesini ölçmüyor) tespit etti; ikisi de kabul edildi.
>
> Payda aynı gün **üç kez** düzeldi (iki case varsayımı + bir yanlış kapsam-dışı kararı).
> İddianın en zayıf halkası sayının kendisi değil, **paydanın nasıl kurulduğudur** — ve bu
> zayıflık ölçülmüş, gizlenmemiştir.
