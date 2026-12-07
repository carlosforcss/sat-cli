/// Generates a SAT catalog enum with:
/// - named variants mapping to SAT code strings
/// - Unknown(String) catch-all for forward compatibility
/// - Deserialize: string → variant or Unknown
/// - Serialize: variant → SAT code string
/// - Display: same as Serialize
/// - `from_code`: SAT code → variant or Unknown
/// - optional `Variant => "code": "label"` syntax adds `label()` (SAT description)
macro_rules! catalog_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $( $variant:ident => $code:literal : $label:literal ),* $(,)?
        }
    ) => {
        catalog_enum! {
            $(#[$meta])*
            pub enum $name {
                $( $variant => $code ),*
            }
        }

        impl $name {
            /// SAT catalog description; `None` for unknown codes.
            pub fn label(&self) -> Option<&'static str> {
                match self {
                    $( $name::$variant => Some($label), )*
                    $name::Unknown(_) => None,
                }
            }
        }
    };
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $( $variant:ident => $code:literal ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub enum $name {
            $( $variant, )*
            Unknown(String),
        }

        impl $name {
            /// Maps a SAT code to its variant; unrecognized codes become `Unknown`.
            pub fn from_code(code: &str) -> Self {
                match code {
                    $( $code => $name::$variant, )*
                    other => $name::Unknown(other.to_string()),
                }
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct V;
                impl<'de> serde::de::Visitor<'de> for V {
                    type Value = $name;
                    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                        write!(f, "a SAT catalog code string")
                    }
                    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<$name, E> {
                        Ok($name::from_code(v))
                    }
                }
                d.deserialize_str(V)
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(match self {
                    $( $name::$variant => $code, )*
                    $name::Unknown(v) => v.as_str(),
                })
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self {
                    $( $name::$variant => write!(f, $code), )*
                    $name::Unknown(v) => write!(f, "{}", v),
                }
            }
        }
    };
}

catalog_enum! {
    /// c_TipoDeComprobante — CFDI document type
    pub enum DocumentType {
        Income    => "I",
        Expense   => "E",
        Transfer  => "T",
        Payment   => "P",
        Payroll   => "N",
    }
}

catalog_enum! {
    /// c_RegimenFiscal — fiscal regime codes
    pub enum FiscalRegime {
        GeneralLegalEntities                 => "601",
        LegalEntitiesNonProfit               => "603",
        SalariedPersons                      => "605",
        RealEstateLeasing                    => "606",
        AlienationOrAcquisition              => "607",
        OtherIncome                          => "608",
        Consolidation                        => "609",
        ForeignResidents                     => "610",
        DividendIncome                       => "611",
        BusinessAndProfessional              => "612",
        InterestIncome                       => "614",
        PrizesIncome                         => "615",
        NoFiscalObligations                  => "616",
        CooperativeSocieties                 => "620",
        FiscalIncorporation                  => "621",
        AgriculturalActivities               => "622",
        OptionalGroupsOfCompanies            => "623",
        Coordinated                          => "624",
        DigitalPlatformIncome                => "625",
        SimplifiedTrustRegime                => "626",
    }
}

catalog_enum! {
    /// c_UsoCFDI — CFDI usage purpose codes
    pub enum CfdiUse {
        // General / investment
        AcquisitionOfGoods          => "G01",
        ReturnsDiscountsBonuses     => "G02",
        GeneralExpenses             => "G03",
        Construction                => "I01",
        TransportationEquipment     => "I02",
        OfficeEquipment             => "I03",
        ComputingEquipment          => "I04",
        CommunicationsEquipment     => "I05",
        ElectricalGenerationEquipment => "I06",
        OtherInvestmentConcepts     => "I07",
        RelatedInvestmentEquipment  => "I08",
        // Personal deductions
        MedicalExpenses             => "D01",
        FuneralExpenses             => "D02",
        Donations                   => "D03",
        MortgageInterest            => "D04",
        RetirementContributions     => "D05",
        MedicalInsurance            => "D06",
        EducationExpenses           => "D07",
        Housing                     => "D08",
        UnionContributions          => "D09",
        DependentCareContributions  => "D10",
        // Special
        NoFiscalEffects             => "S01",
        Payments                    => "CP01",
        Payroll                     => "CN01",
    }
}

catalog_enum! {
    /// c_FormaPago — payment form codes
    pub enum PaymentForm {
        Cash                        => "01",
        NominativeCheck             => "02",
        ElectronicTransfer          => "03",
        CreditCard                  => "04",
        ElectronicWallet            => "05",
        EMoney                      => "06",
        FoodVouchers                => "08",
        PaymentByAssetDelivery      => "12",
        PaymentBySubrogation        => "13",
        PaymentByConsignment        => "14",
        Remission                   => "15",
        Compensation                => "17",
        Novation                    => "23",
        Confusion                   => "24",
        DebtRemission               => "25",
        Prescription                => "26",
        ToCreditorSatisfaction      => "27",
        DebitCard                   => "28",
        ServiceCard                 => "29",
        AdvanceApplication          => "30",
        PaymentIntermediary         => "31",
        Cryptocurrency              => "32",
        ToBeDefined                 => "99",
    }
}

catalog_enum! {
    /// c_MetodoPago — payment method codes
    pub enum PaymentMethod {
        SinglePayment   => "PUE",
        Installments    => "PPD",
    }
}

catalog_enum! {
    /// c_Impuesto — tax type codes
    pub enum TaxType {
        Isr  => "001",
        Iva  => "002",
        Ieps => "003",
    }
}

catalog_enum! {
    /// c_TipoFactor — tax calculation factor type
    pub enum TaxFactor {
        Rate   => "Tasa",
        Amount => "Cuota",
        Exempt => "Exento",
    }
}

catalog_enum! {
    /// c_ObjetoImp — tax object classification
    pub enum TaxObject {
        NotSubject          => "01",
        Subject             => "02",
        SubjectNoBreakdown  => "03",
        SubjectNoTax        => "04",
        SubjectPartial      => "05",
        SubjectNoVatTransfer => "06",
    }
}

catalog_enum! {
    /// c_Exportacion — export type
    pub enum ExportType {
        NotApplicable    => "01",
        Definitive       => "02",
        Temporary        => "03",
        DefinitiveOther  => "04",
    }
}

catalog_enum! {
    /// c_TipoRelacion — CFDI relationship type between linked documents
    pub enum RelationType {
        CreditNote              => "01",
        DebitNote               => "02",
        MerchandiseReturn       => "03",
        Substitution            => "04",
        TransferOfPreviousGoods => "05",
        InvoiceFromTransfer     => "06",
        AdvanceApplication      => "07",
    }
}

catalog_enum! {
    /// c_Moneda — currency codes (ISO 4217 subset used by SAT + common ones)
    pub enum Currency {
        Mxn => "MXN",
        Usd => "USD",
        Eur => "EUR",
        Cad => "CAD",
        Gbp => "GBP",
        Jpy => "JPY",
        Chf => "CHF",
        Aud => "AUD",
        Cny => "CNY",
        Brl => "BRL",
        Cop => "COP",
        Ars => "ARS",
        Clp => "CLP",
        Pen => "PEN",
        Xxx => "XXX",
    }
}

catalog_enum! {
    /// c_PeriodicidadPago (nomina) — payroll payment periodicity
    pub enum PayrollPeriodicity {
        Daily       => "01",
        Weekly      => "02",
        Biweekly    => "03",
        Monthly     => "04",
        Bimonthly   => "05",
        Semiannual  => "06",
        ByUnitWork  => "07",
        ByCommission => "08",
        FixedPrice  => "09",
        TenDay      => "10",
        Other       => "99",
    }
}

catalog_enum! {
    /// c_TipoContrato — employment contract type
    pub enum ContractType {
        Indefinite          => "01",
        SpecificWork        => "02",
        FixedTerm           => "03",
        Seasonal            => "04",
        TrialPeriod         => "05",
        InitialTraining     => "06",
        HourlyPayment       => "07",
        CommissionBased     => "08",
    }
}

catalog_enum! {
    /// c_TipoRegimen (nomina) — payroll regime type
    pub enum PaymentRegime {
        SalariesAndWages             => "02",
        Retirees                     => "03",
        Pensioners                   => "04",
        CooperativeMembers           => "05",
        CivilAssociationMembers      => "06",
        Commissioners                => "07",
        BoardMembers                 => "08",
        ProfessionalServices         => "09",
        ArbitratorsNotariesMediators => "10",
        ConstructionContractors      => "11",
        SeveranceIndemnification     => "13",
    }
}

catalog_enum! {
    /// c_Periodicidad — global invoice periodicity
    pub enum InvoicePeriodicity {
        Daily       => "01",
        Weekly      => "02",
        Biweekly    => "03",
        Monthly     => "04",
        Bimonthly   => "05",
    }
}

catalog_enum! {
    /// c_CveRetenc (Retenciones 1.0 c_Retenciones and 2.0) — kind of withholding certificate
    pub enum RetentionKey {
        ProfessionalServices          => "01": "Servicios profesionales",
        CopyrightRoyalties            => "02": "Regalías por derechos de autor",
        FreightTransport              => "03": "Autotransporte terrestre de carga",
        CommissionAgents              => "04": "Servicios prestados por comisionistas",
        Leasing                       => "05": "Arrendamiento",
        ShareDisposal                 => "06": "Enajenación de acciones",
        IepsGoodsThroughIntermediaries => "07": "Enajenación de bienes objeto de la LIEPS, a través de mediadores, agentes, representantes, corredores, consignatarios o distribuidores",
        RealEstateDisposalDeed        => "08": "Enajenación de bienes inmuebles consignada en escritura pública",
        OtherGoodsDisposal            => "09": "Enajenación de otros bienes, no consignada en escritura pública",
        IndustrialWasteAcquisition    => "10": "Adquisición de desperdicios industriales",
        GoodsAcquisitionDeed          => "11": "Adquisición de bienes consignada en escritura pública",
        OtherGoodsAcquisition         => "12": "Adquisición de otros bienes, no consignada en escritura pública",
        OtherAforeWithdrawals         => "13": "Otros retiros de AFORE",
        Dividends                     => "14": "Dividendos o utilidades distribuidas",
        DistributableRemainder        => "15": "Remanente distribuible",
        Interest                      => "16": "Intereses",
        TrustLeasing                  => "17": "Arrendamiento en fideicomiso",
        ForeignResidentPayments       => "18": "Pagos realizados a favor de residentes en el extranjero",
        StockExchangeOperations       => "19": "Enajenación de acciones u operaciones en bolsa de valores",
        Prizes                        => "20": "Obtención de premios",
        NonBusinessTrusts             => "21": "Fideicomisos que no realizan actividades empresariales",
        PersonalRetirementPlans       => "22": "Planes personales de retiro",
        MortgageInterest              => "23": "Intereses reales deducibles por créditos hipotecarios",
        CapitalDerivatives            => "24": "Operaciones Financieras Derivadas de Capital",
        Other                         => "25": "Otro tipo de retenciones",
        DigitalPlatformServices       => "26": "Servicios mediante Plataformas Tecnológicas",
        FinancialSector               => "27": "Sector Financiero",
        RifPayments                   => "28": "Pagos y retenciones a Contribuyentes del RIF",
    }
}

catalog_enum! {
    /// c_TipoPagoRet — withholding payment type. Retenciones 2.0 uses the codes;
    /// Retenciones 1.0 wrote the description itself ("Pago definitivo" / "Pago provisional").
    pub enum RetentionPaymentType {
        DefinitiveVat        => "01": "Pago definitivo IVA",
        DefinitiveIeps       => "02": "Pago definitivo IEPS",
        DefinitiveIsr        => "03": "Pago definitivo ISR",
        ProvisionalIsr       => "04": "Pago provisional ISR",
        Definitive           => "Pago definitivo": "Pago definitivo",
        Provisional          => "Pago provisional": "Pago provisional",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_key_labels_cover_the_sat_catalog() {
        for code in 1..=28 {
            let code = format!("{code:02}");
            let key = RetentionKey::from_code(&code);
            assert!(key.label().is_some(), "missing label for {code}");
            assert_eq!(key.to_string(), code);
        }
        assert_eq!(RetentionKey::from_code("16"), RetentionKey::Interest);
        assert_eq!(RetentionKey::Interest.label(), Some("Intereses"));
        assert_eq!(
            RetentionKey::from_code("26").label(),
            Some("Servicios mediante Plataformas Tecnológicas")
        );
        assert_eq!(
            RetentionKey::from_code("99"),
            RetentionKey::Unknown("99".to_owned())
        );
        assert_eq!(RetentionKey::from_code("99").label(), None);
    }

    #[test]
    fn retention_payment_type_labels_cover_both_versions() {
        assert_eq!(
            RetentionPaymentType::from_code("01").label(),
            Some("Pago definitivo IVA")
        );
        assert_eq!(
            RetentionPaymentType::from_code("04").label(),
            Some("Pago provisional ISR")
        );
        assert_eq!(
            RetentionPaymentType::from_code("Pago provisional"),
            RetentionPaymentType::Provisional
        );
        assert_eq!(RetentionPaymentType::from_code("05").label(), None);
    }

    #[test]
    fn catalog_serde_round_trips_codes() {
        let key: RetentionKey = serde_json::from_str("\"14\"").unwrap();
        assert_eq!(key, RetentionKey::Dividends);
        assert_eq!(serde_json::to_string(&key).unwrap(), "\"14\"");
        assert_eq!(TaxType::from_code("002"), TaxType::Iva);
    }
}
