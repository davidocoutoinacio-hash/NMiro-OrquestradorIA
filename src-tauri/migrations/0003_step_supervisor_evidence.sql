-- Congela o pacote de evidências (5.3/5.4) exatamente como o supervisor o
-- viu (5.5/5.6), para a etapa 6.4 poder explicar um veredito sem depender
-- de reconstruir a evidência ao vivo — o que poderia divergir (comandos de
-- verificação re-executados podem produzir resultados diferentes) do que
-- realmente fundamentou a decisão registrada em supervisor_verdict_json.
ALTER TABLE steps ADD COLUMN supervisor_evidence_json TEXT;
