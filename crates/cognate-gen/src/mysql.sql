-- One JSON object per row. Never rely on JSON_ARRAYAGG for column order.
SELECT JSON_OBJECT('kind','server','version',VERSION());
SELECT JSON_OBJECT('kind','table','table',table_name,'engine',COALESCE(engine,table_type),
                   'options',COALESCE(create_options,''),'collation',COALESCE(table_collation,''))
FROM information_schema.tables WHERE table_schema=DATABASE() AND table_type<>'VIEW' ORDER BY table_name;
SELECT JSON_OBJECT('kind','view','view',table_name,'definition',COALESCE(view_definition,''))
FROM information_schema.views WHERE table_schema=DATABASE() ORDER BY table_name;
SELECT JSON_OBJECT('kind','column','table',table_name,'extra',extra,'collation',collation_name,
                   'column',JSON_OBJECT('name',column_name,'type',LOWER(column_type),
                     'nullable',JSON_EXTRACT(IF(is_nullable='YES','true','false'),'$'),
                     'default',column_default))
FROM information_schema.columns WHERE table_schema=DATABASE()
  AND table_name NOT IN (SELECT table_name FROM information_schema.views WHERE table_schema=DATABASE())
ORDER BY table_name,ordinal_position;
SELECT JSON_OBJECT('kind','key','table',table_name,'name',index_name,'column',column_name,
                   'unique',IF(non_unique=0,1,0),
                   'supported',IF(index_type='BTREE' AND sub_part IS NULL AND expression IS NULL
                                  AND collation='A' AND is_visible='YES',1,0))
FROM information_schema.statistics WHERE table_schema=DATABASE() ORDER BY table_name,index_name,seq_in_index;
SELECT JSON_OBJECT('kind','reference','table',k.table_name,'name',k.constraint_name,'column',k.column_name,
                   'target',k.referenced_table_name,'field',k.referenced_column_name,
                   'local',IF(k.referenced_table_schema=DATABASE(),1,0),
                   'delete_rule',LOWER(r.delete_rule),'update_rule',LOWER(r.update_rule))
FROM information_schema.key_column_usage k
JOIN information_schema.referential_constraints r
  ON r.constraint_schema=k.constraint_schema AND r.table_name=k.table_name AND r.constraint_name=k.constraint_name
WHERE k.table_schema=DATABASE() AND k.referenced_table_name IS NOT NULL
ORDER BY k.table_name,k.constraint_name,k.ordinal_position;
SELECT JSON_OBJECT('kind','unsupported','table',table_name,'feature',CONCAT('CHECK ',constraint_name))
FROM information_schema.table_constraints WHERE table_schema=DATABASE() AND constraint_type='CHECK';
SELECT JSON_OBJECT('kind','unsupported','table',event_object_table,'feature',CONCAT('trigger ',trigger_name))
FROM information_schema.triggers WHERE trigger_schema=DATABASE();
