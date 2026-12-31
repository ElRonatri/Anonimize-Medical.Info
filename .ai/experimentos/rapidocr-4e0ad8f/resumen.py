import csv, json, statistics
from pathlib import Path

rows = list(map(json.loads, Path("resultados.jsonl").read_text().splitlines()))
assert len(rows) == len({(r["degradation"], r["case"], r["ppp"]) for r in rows}) == 96
assert all(r["ocr_pages"] == r["pages"] for r in rows)
degs = list(dict.fromkeys(r["degradation"] for r in rows))
assert len(degs) == 6
table = []
for deg in degs + ["total"]:
    for dpi in [200, 150]:
        part = [r for r in rows if r["ppp"] == dpi and deg in (r["degradation"], "total")]

        def total(key):
            return sum(len(r[key]) if isinstance(r[key], list) else r[key] or 0 for r in part)

        table.append(
            dict(
                escenario=deg,
                ppp=dpi,
                documentos=len(part),
                paginas=total("pages"),
                datos=total("values"),
                segundos=round(total("seconds"), 3),
                CER_pct=round(100 * total("errors") / total("characters"), 3),
                clinicos_presentes=total("kept"),
                clinicos=total("clinical"),
                deteccion=total("detection_leaks"),
                aprox_deteccion=total("near_detection"),
                fugas_pdf=total("export_leaks"),
                aprox_pdf=total("near_export"),
                pdf_con_alerta=sum(bool(r["export_leaks"] or r["near_export"]) for r in part),
                bloqueos=total("blocked"),
                sin_texto=total("pages_without_text"),
            )
        )
with open("resumen.csv", "w") as f:
    w = csv.DictWriter(f, lineterminator="\n", fieldnames=table[0].keys())
    w.writeheader()
    w.writerows(table)
for d in table:
    print(*d.values())
for r in rows:
    if r["near_export"] or r["export_leaks"]:
        print(r["ppp"], r["degradation"], r["case"], r["export_leaks"], r["near_export"])
