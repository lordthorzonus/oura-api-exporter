# Prints one schema of the Oura OpenAPI spec with property types.
# Usage: jq -c --arg s PublicDailySpO2 -f dev/oura/openapi-schema.jq dev/oura/openapi.json
# dev/oura/openapi.json is version 1.44 from https://cloud.ouraring.com/v2/static/json/openapi-1.44.json,
# linked from https://cloud.ouraring.com/v2/docs.
def t: if .anyOf then [.anyOf[] | (.type // ."$ref" // .format)] else (.type // ."$ref" // .allOf // .enum) end;
.components.schemas[$s] | {description, required, enum, props: ((.properties // {}) | map_values(t))}
