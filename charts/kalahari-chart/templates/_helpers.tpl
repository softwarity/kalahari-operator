{{- define "kalahari.name" -}}
{{- default "kalahari" .Values.nameOverride | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "kalahari.fullname" -}}
{{- if .Values.fullnameOverride -}}
{{- .Values.fullnameOverride | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- printf "%s" .Release.Name | trunc 63 | trimSuffix "-" -}}
{{- end -}}
{{- end -}}

{{- define "kalahari.labels" -}}
app.kubernetes.io/name: {{ include "kalahari.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/version: {{ .Values.image.tag | default .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version }}
{{- end -}}

{{- define "kalahari.selector" -}}
app.kubernetes.io/name: {{ include "kalahari.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}

{{/* The ConfigMap holding kalahari.toml (or broker.xml). */}}
{{- define "kalahari.configMap" -}}
{{- default (printf "%s-config" (include "kalahari.fullname" .)) .Values.existingConfigMap -}}
{{- end -}}

{{/* The Secret of the admin user (username, password). */}}
{{- define "kalahari.adminSecret" -}}
{{- default (printf "%s-admin" (include "kalahari.fullname" .)) .Values.admin.existingSecret -}}
{{- end -}}

{{/* The Secret of the operator's user (username, password). */}}
{{- define "kalahari.operatorSecret" -}}
{{- default (printf "%s-operator" (include "kalahari.fullname" .)) .Values.operator.existingSecret -}}
{{- end -}}

{{/* The admin API over HTTPS. */}}
{{- define "kalahari.adminTls" -}}
{{- if and .Values.tls.secretName .Values.tls.admin -}}true{{- end -}}
{{- end -}}

{{/*
A password kept across upgrades: the one already in the Secret, else a new
random one. Arguments: (list $ secretName).
*/}}
{{- define "kalahari.password" -}}
{{- $root := index . 0 -}}
{{- $old := lookup "v1" "Secret" $root.Release.Namespace (index . 1) -}}
{{- if and $old $old.data (hasKey $old.data "password") -}}
{{- index $old.data "password" -}}
{{- else -}}
{{- randAlphaNum 32 | b64enc -}}
{{- end -}}
{{- end -}}
