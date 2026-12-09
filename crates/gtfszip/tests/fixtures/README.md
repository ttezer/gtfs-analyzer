# Aşama 1 referans arşivleri

Bu dizin `gtfszip` okuyucusunun geliştirme aşamasında kullanılacak küçük, tekrarlanabilir ZIP örneklerini içerir. `generate.py` yalnızca Python standart kütüphanesini kullanır; son kullanıcı/üretim kodu tarafından çağrılmaz.

Arşivleri yeniden üretmek için:

```sh
python3 generate.py
```

Ham DEFLATE akışlarını ayrı üretici oluşturur:

```sh
python3 deflate/generate.py
```

`manifest.json` her örneğin amacını, beklenen açılmış baytlarını veya beklenen hata/teşhis sonucunu açıklar. ZIP64 veri tanımlayıcılarında imzalı 24 bayt ve imzasız 20 bayt biçimleri ayrı örneklerdir; ZIP64 eki yalnız merkez dizininde bulunan örnek BODS'un yerel başlıksız düzenini küçük boyutta temsil eder. Merkez dizini bölünme örneğinde `split_offsets`, test kaynağının hangi bayt sınırlarında parçalanacağını belirtir. Aynı boyut ve CRC32'ye sahip farklı içerikli kopya da CRC eşitliğinin bayt karşılaştırmasını atlamadığını sınamak için bulunur.

`behavior_scenarios` arşiv dosyasının tek başına ifade edemediği kaynak okuma davranışlarını tarif eder: kısmi tüketim ve önden okuma, eşzamanlı bağımsız okuyucular, teşhis örneği/sayaç sınırları.

`deflate/` dizini, ZIP sarmalayıcısı olmayan ham DEFLATE akışlarını ve beklenen açılmış baytları içerir. Pencere mesafesi/sarma, örtüşen kopya, azami 258 bayt uzunluk, üç blok türünün tek akışta kullanılması ve bozuk ağaç/sembol/sınır örnekleri burada bulunur. Geçerli eksik-ağaç biçimleri de örneklenir: uzunluğu 1 olan tek mesafe kodu ve mesafe kodları olmadan yalnız literal içeren blok. Geçerli arşiv üreticisinin kullandığı Python ve zlib sürümleri ana manifestte kaydedilir. Yeniden üretim araç zincirine bağlı olabilir; CI bu betikleri çalıştırıp depodaki fixture'larla hash karşılaştırması yapmamalı. Depodaki `.zip`, `.deflate` ve `.expected` dosyaları referansın kendisidir.

DEFLATE çözücü testleri her geçerli akışı bir baytlık parçalarla da beslemelidir. `truncated_mid_fixed_block` EOF'un başarı gibi raporlanmadığını doğrular.

Hatalı örneklerin tamamı küçüktür. Fuzzing veya kötü niyetli girdi çalışmaları daha sonra ve bellek sınırı altında yapılmalıdır.
