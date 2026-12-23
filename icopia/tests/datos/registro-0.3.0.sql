-- Registry written by the real 0.3.0 code (tag v0.3.0) after one round and one release with made-up photos.
-- Not to be edited or regenerated with newer code: tests/upgrade.rs checks that it can still be opened.
BEGIN TRANSACTION;
CREATE TABLE assets(
  id TEXT PRIMARY KEY,
  biblioteca TEXT NOT NULL,
  nombre_base TEXT NOT NULL,
  fecha TEXT NOT NULL,
  fecha_unix INTEGER NOT NULL,
  mes TEXT NOT NULL,
  visto_en_lista INTEGER NOT NULL,
  borrado_icloud TEXT,
  liberable INTEGER NOT NULL DEFAULT 1,
  agregado_unix INTEGER
, sesion_borrado TEXT);
INSERT INTO "assets" VALUES('A1','PrimarySync','IMG_1','2020-05-10T12:00:00-03:00',1589122800,'2020-05',1797989302,NULL,1,1589122800,NULL);
INSERT INTO "assets" VALUES('B1','PrimarySync','IMG_2','2020-05-11T12:00:00-03:00',1589209200,'2020-05',1797989302,NULL,1,1589209200,NULL);
INSERT INTO "assets" VALUES('B2','PrimarySync','IMG_2','2020-05-11T13:00:00-03:00',1589212800,'2020-05',1797989302,NULL,1,1589212800,NULL);
INSERT INTO "assets" VALUES('C1','SharedSync-AB','IMG_3','2020-06-01T12:00:00-03:00',1591023600,'2020-06',1797989302,NULL,1,1591023600,NULL);
INSERT INTO "assets" VALUES('D1','PrimarySync','IMG_4','2019-12-31T22:30:00-03:00',1577842200,'2019-12',1797989302,'2026-12-22T22:28:23.701607300-03:00',1,1577842200,'20261222-222823');
INSERT INTO "assets" VALUES('F1','PrimarySync','IMG_5','2021-01-01T12:00:00-03:00',1609513200,'2021-01',1797989302,NULL,1,1609513200,NULL);
INSERT INTO "assets" VALUES('T1','PrimarySync','IMG_6','2021-02-01T12:00:00-03:00',1612191600,'2021-02',1797989302,NULL,1,1612191600,NULL);
INSERT INTO "assets" VALUES('U1','PrimarySync','IMG_7','2021-03-01T10:00:00-03:00',1614603600,'2021-03',1797989302,NULL,0,1614603600,NULL);
CREATE TABLE meta(clave TEXT PRIMARY KEY, valor TEXT NOT NULL);
INSERT INTO "meta" VALUES('marca_lista','1797989302');
INSERT INTO "meta" VALUES('liberar_progreso','{"fase":"terminado","hechos":1,"total":1,"bytes_hechos":214,"bytes_total":214,"inicio_unix":1797989303,"actualizado_unix":1797989303,"borrados":1,"fallidos":0,"dias":30,"en_pausa":false,"cancelado":false,"sesion":"20261222-222823"}');
CREATE TABLE partes(
  asset_id TEXT NOT NULL REFERENCES assets(id),
  tipo TEXT NOT NULL,
  extension TEXT NOT NULL,
  tamano INTEGER NOT NULL,
  checksum_apple TEXT NOT NULL,
  url TEXT NOT NULL,
  ruta TEXT,
  ruta_clave TEXT UNIQUE,
  estado TEXT NOT NULL DEFAULT 'pendiente',
  sha256 TEXT,
  intentos INTEGER NOT NULL DEFAULT 0,
  proximo_intento INTEGER NOT NULL DEFAULT 0,
  ultimo_error TEXT,
  sha_pendiente TEXT,
  estructura_atipica INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(asset_id, tipo)
);
INSERT INTO "partes" VALUES('A1','original','HEIC',5032,'c','http://127.0.0.1:9/a','2020\2020-05\IMG_1.HEIC','2020\2020-05\img_1.heic','verificado','fecea77e84fa7caeb32d2f8462046d1859b8e058ac79de349e2f36ee204f65ae',0,0,NULL,NULL,0);
INSERT INTO "partes" VALUES('A1','live','MOV',3028,'c','http://127.0.0.1:9/am','2020\2020-05\IMG_1.MOV','2020\2020-05\img_1.mov','verificado','3eb8b50541a6884dc548799a0c72546146107b07fdf3ed70da81c0677666259b',0,0,NULL,NULL,0);
INSERT INTO "partes" VALUES('B1','original','JPG',4014,'c','http://127.0.0.1:9/b','2020\2020-05\IMG_2.JPG','2020\2020-05\img_2.jpg','verificado','7552345825e0207d84908149a03746b8606f161a582ecbb47697469955e7e551',0,0,NULL,NULL,0);
INSERT INTO "partes" VALUES('B1','editada','JPG',4114,'c','http://127.0.0.1:9/be','2020\2020-05\IMG_2 (editada).JPG','2020\2020-05\img_2 (editada).jpg','verificado','cb50a1a984a482b6181e28608b2b1ee24e7c4db359f470166c4792d6a8204275',0,0,NULL,NULL,0);
INSERT INTO "partes" VALUES('B1','alternativa','JPG',4214,'c','http://127.0.0.1:9/ba','2020\2020-05\IMG_2 (alternativa).JPG','2020\2020-05\img_2 (alternativa).jpg','verificado','f461c61ba01c8a6151eadc58685688bb59c2d0e55f8c4577a6628a97e2ba11ed',0,0,NULL,NULL,0);
INSERT INTO "partes" VALUES('B2','original','JPG',4314,'c','http://127.0.0.1:9/b2','2020\2020-05\IMG_2 (b2).JPG','2020\2020-05\img_2 (b2).jpg','verificado','339b4ccfb960a32a0f5090d10d0b0a0769efe64eebe8414895d913859dfe41eb',0,0,NULL,NULL,0);
INSERT INTO "partes" VALUES('C1','original','JPG',314,'c','http://127.0.0.1:9/c','2020\2020-06\IMG_3.JPG','2020\2020-06\img_3.jpg','verificado','fbfcc5c606778aed52198bf73940bc5238ac93f0b9e171ff12b99d7492090c49',0,0,NULL,NULL,0);
INSERT INTO "partes" VALUES('D1','original','JPG',214,'c','http://127.0.0.1:9/d','2019\2019-12\IMG_4.JPG','2019\2019-12\img_4.jpg','verificado','9f5aa9fad2f7e3564153522480d4fba6647aa25f1cc442a4298ea857333a5ea5',0,0,NULL,NULL,0);
INSERT INTO "partes" VALUES('F1','original','JPG',24,'c','http://127.0.0.1:9/f','2021\2021-01\IMG_5.JPG','2021\2021-01\img_5.jpg','pendiente',NULL,1,1797989308,'iCloud rechazó un enlace recién pedido (HTTP 403)',NULL,0);
INSERT INTO "partes" VALUES('T1','original','JPG',512,'c','http://127.0.0.1:9/t','2021\2021-02\IMG_6.JPG','2021\2021-02\img_6.jpg','verificado','ff5f731faab6206d35962427a5b18201af1887da809ca0a57b3fee12cda7a021',0,0,NULL,NULL,1);
INSERT INTO "partes" VALUES('U1','original','JPG',614,'c','http://127.0.0.1:9/u','2021\2021-03\IMG_7.JPG','2021\2021-03\img_7.jpg','verificado','e6a7771e3116e9633d0b0fb1b26a1c2e3be065f4e6d59e01a00b85e304f3be1c',0,0,NULL,NULL,0);
CREATE INDEX partes_estado ON partes(estado, proximo_intento);
COMMIT;
